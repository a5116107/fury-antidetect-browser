// SPDX-License-Identifier: AGPL-3.0-or-later
//! Recurring slots use the same durable Sessions, claim fence and task executor.
use super::*;
#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(tag="kind",rename_all="snake_case",deny_unknown_fields)]
pub enum Trigger { Interval {every_minutes:u32,runs:u32,start_at_ms:u64},OnOpen {runs:u32} }
impl Spec {
    pub fn occurrences(&self)->u32 {match self.trigger{Some(Trigger::Interval{runs,..}|Trigger::OnOpen{runs})=>runs,None=>self.days}}
    pub(super) fn check_trigger(&self)->anyhow::Result<()> {
        if let Some(trigger)=&self.trigger {
            if self.action!=Action::Workflow || self.once_at_ms.is_some() || self.days!=1 || self.set_stage || !self.urls.is_empty()
                || self.workflow.as_ref().is_some_and(|w|w.debug) || !(1..=100).contains(&self.occurrences()) {
                return Err(err("task.triggerInvalid"));
            }
            if let Trigger::Interval{every_minutes,runs,start_at_ms}=*trigger {
                if !(1..=1440).contains(&every_minutes)||start_at_ms==0||start_at_ms.saturating_add(u64::from(runs-1)*u64::from(every_minutes)*60_000)>32_503_680_000_000 {return Err(err("task.triggerInvalid"));}
            }
            if matches!(trigger,Trigger::OnOpen{..})&&self.close_after{return Err(err("task.triggerInvalid"));}
        }Ok(())
    }
    pub(super) fn trigger_tracks(&self,targets:&[Target],now:u64)->anyhow::Result<BTreeMap<String,Track>> {
        let Some(trigger)=&self.trigger else{return Ok(BTreeMap::new())};
        if targets.iter().any(|t|!t.is_local()||t.resource!=Resource::Profile||t.server.is_some()) {return Err(err("task.triggerLocal"));}
        if let Trigger::Interval{start_at_ms,..}=trigger {if start_at_ms.saturating_add(30_000)<now{return Err(err("task.triggerTime"));}}
        Ok(targets.iter().map(|t|(t.id.clone(),Track{sessions:(0..self.occurrences()).map(|i|Session{run_id:run_id(),at_ms:match *trigger {
            Trigger::Interval{every_minutes,start_at_ms,..}=>start_at_ms+u64::from(i)*u64::from(every_minutes)*60_000,Trigger::OnOpen{..}=>0},
            opened_generation:None,urls:Vec::new(),started_ms:None,ended:None}).collect(),..Default::default()})).collect())
    }
}
pub(super) fn authority_error(code:&str)->bool {
    matches!(code,"script.untrusted"|"script.runtimeChanged"|"script.runtimeMissing"|"script.chromiumOnly"|"script.localOnly"|"wf.secret"|"wf.version"|"wf.missing")
}
impl Farm {
    pub(super) fn valid_trigger_tracks(&self)->bool {
        if self.spec.trigger.is_none(){return self.tracks.values().all(|tr|tr.sessions.iter().all(|s|s.opened_generation.is_none()));}
        self.tracks.len()==self.targets.len()&&self.targets.iter().all(|t|t.is_local()&&t.resource==Resource::Profile&&t.server.is_none()
            &&self.tracks.get(&t.id).is_some_and(|tr|tr.sessions.len()==self.spec.occurrences() as usize&&tr.days_done<=self.spec.occurrences()
                &&tr.sessions.iter().all(|s|s.urls.is_empty()&&uuid::Uuid::parse_str(&s.run_id).is_ok()
                    &&match self.spec.trigger{Some(Trigger::OnOpen{..})=>s.opened_generation.as_deref().is_none_or(|g|uuid::Uuid::parse_str(g).is_ok())&&(!s.in_flight()||s.opened_generation.is_some()),
                        _=>s.opened_generation.is_none()})))
    }
    pub(super) fn skip_trigger_slots(&mut self,now:u64,reason:&str,expired_only:bool) {
        let Some(Trigger::Interval{every_minutes,..})=self.spec.trigger else{return};
        let window=if expired_only {u64::from(every_minutes)*60_000}else{0};
        let mut changed=false;
        for (pid,track) in &mut self.tracks {
            for slot in track.sessions.iter_mut().filter(|s|s.waiting()&&s.at_ms.saturating_add(window)<=now) {
                slot.ended=Some(Outcome::Skipped{why:reason.into()});
                self.history.push(Run{id:slot.run_id.clone(),profile_id:pid.clone(),planned_ms:slot.at_ms,started_ms:now,finished_ms:Some(now),
                    state:"skipped".into(),phase:"finished".into(),done:0,total:0,code:Some(reason.into())});changed=true;
            }
            track.days_done=track.sessions.iter().filter(|s|s.ended.is_some()).count() as u32;
        }
        if changed {self.revision+=1;self.trim_history();}
    }
    pub(super) fn trim_history(&mut self) {
        while self.history.len()>100 {
            if let Some(index)=self.history.iter().position(|r|r.state!="running"){self.history.remove(index);}else{break;}
        }
    }
}
impl Farms {
    pub fn watches_open(&self,pid:&str)->bool {
        if self.error.is_some(){return false;}
        self.list.iter().any(|f|matches!(f.spec.trigger,Some(Trigger::OnOpen{..}))&&!f.cancelled&&!f.paused&&!f.review_required
            &&f.targets.iter().any(|t|t.id==pid&&t.is_local())&&f.tracks.get(pid).is_some_and(|tr|tr.sessions.iter().any(Session::waiting)))
    }
    pub fn opened(&mut self,pid:&str,generation:&str,now:u64)->anyhow::Result<Vec<Start>> {
        if self.error.is_some(){return Err(err("task.storage"));}
        uuid::Uuid::parse_str(generation).map_err(|_|err("task.changed"))?;
        let mut occupied=self.occupied();let mut capacity=6usize.saturating_sub(occupied.len());let mut starts=Vec::new();
        for f in self.list.iter_mut().filter(|f|matches!(f.spec.trigger,Some(Trigger::OnOpen{..}))&&!f.cancelled&&!f.paused&&!f.review_required) {
            let room=f.spec.at_once as usize>f.in_flight();
            let Some(tr)=f.tracks.get_mut(pid) else{continue};
            if tr.sessions.iter().any(|s|s.opened_generation.as_deref()==Some(generation)){continue;}
            let Some(slot)=tr.sessions.iter_mut().find(|s|s.waiting()) else{continue};
            slot.at_ms=now;slot.opened_generation=Some(generation.into());
            let target=f.targets.iter().find(|t|t.id==pid).unwrap();
            if !room||capacity==0||occupied.contains(&target.owner_key()) {
                slot.ended=Some(Outcome::Skipped{why:"task.triggerBusy".into()});
                f.history.push(Run{id:slot.run_id.clone(),profile_id:pid.into(),planned_ms:now,started_ms:now,finished_ms:Some(now),
                    state:"skipped".into(),phase:"finished".into(),done:0,total:0,code:Some("task.triggerBusy".into())});
                tr.days_done=tr.sessions.iter().filter(|s|s.ended.is_some()).count() as u32;f.revision+=1;f.trim_history();
            }else{occupied.insert(target.owner_key());capacity-=1;starts.push(Self::take(f,pid,now));}
        }
        self.save()?;Ok(starts)
    }
    pub(super) fn step_triggers(&mut self,now:u64,open:&HashSet<String>,occupied:&mut HashSet<(Resource,String)>,capacity:&mut usize)->Vec<Start> {
        let mut starts=Vec::new();
        for f in self.list.iter_mut().filter(|f|matches!(f.spec.trigger,Some(Trigger::Interval{..}))&&!f.cancelled&&!f.paused&&!f.review_required) {
            f.skip_trigger_slots(now,"task.triggerMissed",true);
            let mut room=(f.spec.at_once as usize).saturating_sub(f.in_flight());
            for target in f.targets.clone() {
                let Some(track)=f.tracks.get_mut(&target.id) else{continue};
                let busy=track.sessions.iter().any(Session::in_flight)||open.contains(&target.id)||occupied.contains(&target.owner_key());
                let mut changed=false;
                for s in track.sessions.iter_mut().filter(|s|s.waiting()&&s.at_ms<=now) {
                    if busy {s.ended=Some(Outcome::Skipped{why:"task.triggerBusy".into()});
                        f.history.push(Run{id:s.run_id.clone(),profile_id:target.id.clone(),planned_ms:s.at_ms,started_ms:now,finished_ms:Some(now),
                            state:"skipped".into(),phase:"finished".into(),done:0,total:0,code:Some("task.triggerBusy".into())});changed=true;
                    }
                }
                track.days_done=track.sessions.iter().filter(|s|s.ended.is_some()).count() as u32;
                let ready=!busy&&track.sessions.iter().any(|s|s.waiting()&&s.at_ms<=now)&&room>0&&*capacity>0;
                if changed {f.revision+=1;f.trim_history();}
                if ready {starts.push(Self::take(f,&target.id,now));occupied.insert(target.owner_key());room-=1;*capacity-=1;}
            }
        }starts
    }
}
