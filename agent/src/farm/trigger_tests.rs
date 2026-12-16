// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;
use serde_json::json;
use rand::SeedableRng;
fn spec(start:u64,runs:u32)->Spec {
    let mut value=serde_json::to_value(super::task_tests::once()).unwrap();
    let graph=crate::workflow::Graph{steps:vec![crate::workflow::Step{id:run_id(),label:"Wait".into(),action:crate::workflow::Action::Wait{milliseconds:1}}],..Default::default()};
    let invocation=crate::workflow::Invocation{id:run_id(),version:1,digest:crate::workflow::graph_digest(&graph).unwrap(),definition:graph,..Default::default()};
    value["action"]=json!("workflow");value["urls"]=json!([]);value["workflow"]=json!(invocation);value["once_at_ms"]=json!(null);
    value["trigger"]=json!({"kind":"interval","every_minutes":1,"runs":runs,"start_at_ms":start});
    serde_json::from_value(value).unwrap()
}
fn target(id:&str)->Target {Target{resource:Resource::Profile,id:id.into(),name:id.into(),origin:"local".into(),timezone:Some("Etc/UTC".into()),server:None}}
fn step_at(f:&mut Farms,t:u64,open:&[&str])->Vec<Start>{f.step(Utc.timestamp_millis_opt(t as i64).unwrap(),&open.iter().map(|s|s.to_string()).collect(),&mut rand::rngs::StdRng::seed_from_u64(3))}
#[test]
fn interval_fixed_slots_are_durable_never_overlap_and_show_skipped_slots() {
    let dir=crate::tmp::TempDir::new("trigger");let mut f=Farms::load(dir.join("farms.json"));
    let start=ms(Utc::now())+1000;let id=f.create(spec(start,3),vec![target("a")],start-1000).unwrap();
    assert_eq!(f.list[0].tracks["a"].sessions.len(),3);
    assert!(step_at(&mut f,start-1,&[]).is_empty());let first=step_at(&mut f,start,&[]);assert_eq!(first.len(),1);
    assert!(step_at(&mut f,start+60_000,&[]).is_empty());
    assert!(f.list[0].history.iter().any(|r|r.state=="skipped"&&r.code.as_deref()==Some("task.triggerBusy")));
    f.finish(&id,"a",first[0].plan.run_id.as_ref().unwrap(),Outcome::Done{sites:1,cookies:0},start+65_000).unwrap();
    assert!(!f.list[0].finished());let third=step_at(&mut f,start+120_000,&[]);assert_eq!(third.len(),1);
    f.finish(&id,"a",third[0].plan.run_id.as_ref().unwrap(),Outcome::Done{sites:1,cookies:0},start+125_000).unwrap();
    assert!(f.list[0].finished());assert_eq!(f.list[0].tracks["a"].days_done,3);assert!(step_at(&mut f,start+180_000,&[]).is_empty());
}
#[test]
fn interval_open_browser_and_expired_slots_never_queue_catch_up() {
    let dir=crate::tmp::TempDir::new("trigger");let mut f=Farms::load(dir.join("farms.json"));
    let start=ms(Utc::now())+1000;f.create(spec(start,4),vec![target("a")],start-1000).unwrap();
    assert!(step_at(&mut f,start,&["a"]).is_empty());let starts=step_at(&mut f,start+120_000,&[]);assert_eq!(starts.len(),1);
    assert_eq!(f.list[0].history.iter().filter(|r|r.state=="skipped").count(),2);
    assert_eq!(f.list[0].history[0].code.as_deref(),Some("task.triggerBusy"));assert_eq!(f.list[0].history[1].code.as_deref(),Some("task.triggerMissed"));
}
#[test]
fn interval_restart_and_resume_skip_past_slots_but_keep_future() {
    let dir=crate::tmp::TempDir::new("trigger");let path=dir.join("farms.json");let mut f=Farms::load(path.clone());
    let start=ms(Utc::now())-1000;let id=f.create(spec(start,3),vec![target("a")],start).unwrap();drop(f);
    let mut f=Farms::load(path);assert!(f.list[0].tracks["a"].sessions[0].ended.is_some());assert!(step_at(&mut f,start+2000,&[]).is_empty());
    f.pause(&id,true).unwrap();f.list[0].tracks.get_mut("a").unwrap().sessions[1].at_ms=ms(Utc::now())-1;f.save().unwrap();f.pause(&id,false).unwrap();
    assert!(f.list[0].tracks["a"].sessions[1].ended.is_some());assert_eq!(step_at(&mut f,start+120_000,&[]).len(),1);
}
#[test]
fn interval_validation_and_legacy_schedule_are_explicit() {
    let start=ms(Utc::now())+1000;let baseline=serde_json::to_value(super::task_tests::once()).unwrap();assert!(baseline.get("trigger").is_none());
    let mut value=serde_json::to_value(spec(start,3)).unwrap();
    for (key,number) in [("runs",0),("runs",101),("every_minutes",0),("every_minutes",1441)]{
        let mut bad=value.clone();bad["trigger"][key]=json!(number);assert!(serde_json::from_value::<Spec>(bad).unwrap().check().is_err());
    }
    value["once_at_ms"]=json!(start);assert!(serde_json::from_value::<Spec>(value).unwrap().check().is_err());
    let dir=crate::tmp::TempDir::new("trigger");let mut f=Farms::load(dir.join("farms.json"));let mut remote=target("a");remote.origin="team".into();assert!(f.create(spec(start,3),vec![remote],start).is_err());
}
#[test]
fn interval_storage_failure_leaks_no_claim_and_revoked_authority_pauses_future() {
    let dir=crate::tmp::TempDir::new("trigger");let mut f=Farms::load(dir.join("farms.json"));let start=ms(Utc::now())+1000;
    let id=f.create(spec(start,3),vec![target("a")],start-1000).unwrap();
    std::fs::create_dir(f.path.with_extension("json.tmp")).unwrap();assert!(step_at(&mut f,start,&[]).is_empty());assert!(f.list[0].history.is_empty());
    std::fs::remove_dir(f.path.with_extension("json.tmp")).unwrap();let run=step_at(&mut f,start,&[]).remove(0);
    f.fail(&id,"a",run.plan.run_id.as_ref().unwrap(),"script.untrusted").unwrap();assert!(f.list[0].paused&&f.list[0].review_required);assert!(step_at(&mut f,start+60_000,&[]).is_empty());
}
#[test]
fn on_open_binds_one_generation_and_never_dispatches_on_a_timer_or_replays() {
    let dir=crate::tmp::TempDir::new("trigger");let path=dir.join("farms.json");let mut f=Farms::load(path.clone());let now=ms(Utc::now());
    let mut s=spec(now,3);s.trigger=Some(Trigger::OnOpen{runs:3});s.close_after=false;let id=f.create(s,vec![target("a")],now).unwrap();
    assert!(step_at(&mut f,now,&["a"]).is_empty());assert!(f.watches_open("a"));
    let generation=run_id();let first=f.opened("a",&generation,now).unwrap();assert_eq!(first.len(),1);assert_eq!(first[0].borrowed_generation.as_deref(),Some(generation.as_str()));
    assert!(f.opened("a",&generation,now+1).unwrap().is_empty());assert!(f.opened("a",&run_id(),now+2).unwrap().is_empty());
    assert_eq!(f.list[0].history.iter().filter(|r|r.state=="skipped").count(),1);
    let run=first[0].plan.run_id.as_ref().unwrap();assert_eq!(f.work(&id,"a",run).unwrap().borrowed_generation,Some(generation));
    drop(f);let mut f=Farms::load(path);assert!(f.list[0].review_required&&f.list[0].paused);assert!(step_at(&mut f,now+1000,&[]).is_empty());
    assert!(f.retry(&id,std::slice::from_ref(run),true,now+1000).is_err());f.acknowledge(&id).unwrap();f.pause(&id,false).unwrap();assert!(step_at(&mut f,now+1001,&[]).is_empty());
    assert_eq!(f.opened("a",&run_id(),now+1002).unwrap().len(),1);
}
#[test]
fn on_open_pause_cancel_and_failed_write_do_not_create_late_events() {
    let dir=crate::tmp::TempDir::new("trigger");let mut f=Farms::load(dir.join("farms.json"));let now=ms(Utc::now());let mut s=spec(now,2);s.trigger=Some(Trigger::OnOpen{runs:2});s.close_after=false;
    let id=f.create(s,vec![target("a")],now).unwrap();f.pause(&id,true).unwrap();assert!(!f.watches_open("a"));assert!(f.opened("a",&run_id(),now).unwrap().is_empty());
    f.pause(&id,false).unwrap();std::fs::create_dir(f.path.with_extension("json.tmp")).unwrap();assert!(f.opened("a",&run_id(),now).is_err());assert!(f.list[0].history.is_empty());
    std::fs::remove_dir(f.path.with_extension("json.tmp")).unwrap();assert!(step_at(&mut f,now+60_000,&[]).is_empty());
    f.cancel(&id).unwrap();assert!(!f.watches_open("a"));assert!(f.opened("a",&run_id(),now+60_001).unwrap().is_empty());
}

#[test]
fn damaged_saved_trigger_tracks_never_gain_remote_or_borrowed_authority() {
    for mutation in ["team","missing","forged_generation"] {
        let dir=crate::tmp::TempDir::new("trigger");let path=dir.join("farms.json");let mut f=Farms::load(path.clone());let start=ms(Utc::now())+1000;
        f.create(spec(start,3),vec![target("a")],start-1000).unwrap();
        if mutation=="team"{f.list[0].targets[0].origin="team".into();}
        if mutation=="missing"{f.list[0].tracks.clear();}
        if mutation=="forged_generation"{f.list[0].tracks.get_mut("a").unwrap().sessions[0].opened_generation=Some(run_id());}
        f.save().unwrap();drop(f);let before=std::fs::read(&path).unwrap();let mut f=Farms::load(path.clone());assert!(f.error.is_some());assert!(step_at(&mut f,start,&[]).is_empty());assert_eq!(std::fs::read(path).unwrap(),before);
    }
}
