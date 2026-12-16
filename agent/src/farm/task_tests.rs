// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;
use rand::SeedableRng;
pub(super) fn once() -> Spec {
    Spec {
        request_id: None,
        action: Action::Warm,
        workflow: None,
        once_at_ms: Some(1),
        trigger: None,
        close_after: true,
        name: "Task".into(),
        urls: vec!["https://fixture.invalid/".into()],
        days: 1,
        sites_per_day: (1, 1),
        hours: (0, 24),
        dwell_seconds: (1, 1),
        follow_link: false,
        at_once: 6,
        set_stage: false,
    }
}
fn target(id: &str, origin: &str) -> Target {
    Target {
        resource: Resource::Profile,
        id: id.into(),
        name: id.into(),
        origin: origin.into(),
        timezone: Some("UTC".into()),
        server: None,
    }
}
fn now() -> DateTime<Utc> {
    Utc::now()
}
fn step(f: &mut Farms) -> Vec<Start> {
    f.step(
        now(),
        &HashSet::new(),
        &mut rand::rngs::StdRng::seed_from_u64(1),
    )
}

#[test]
fn task_mutations_reject_a_stale_revision_without_changing_saved_state() {
    let dir=crate::tmp::TempDir::new("task-revision");let path=dir.join("farms.json");
    let mut farms=Farms::load(path.clone());let id=farms.create(once(),vec![target("a","local")],0).unwrap();
    let revision=farms.list[0].revision;
    farms.expect_revision(&id,Some(revision)).unwrap();farms.pause(&id,true).unwrap();
    let saved=std::fs::read(&path).unwrap();
    assert!(farms.expect_revision(&id,Some(revision)).is_err());
    assert_eq!(std::fs::read(&path).unwrap(),saved);
    farms.expect_revision(&id,Some(farms.list[0].revision)).unwrap();farms.cancel(&id).unwrap();
    assert!(farms.list[0].cancelled);
    farms.expect_revision(&id,None).unwrap();
}

#[test]
fn device_tasks_use_typed_local_targets_and_the_existing_claim_fence() {
    let dir=crate::tmp::TempDir::new("device-task-schedule");
    let mut f=Farms::load(dir.join("farms.json"));
    let mut value=serde_json::to_value(once()).unwrap();
    value["action"]=serde_json::json!("device_start");value["urls"]=serde_json::json!([]);
    value["close_after"]=serde_json::json!(false);
    let spec:Spec=serde_json::from_value(value).expect("The sole scheduler understands device start");
    let device:Target=serde_json::from_value(serde_json::json!({"id":"same-id","name":"Device","origin":"local","resource":"device"})).unwrap();
    let mut wrong=device.clone();wrong.origin="team".into();assert!(f.create(spec.clone(),vec![wrong],0).is_err());
    let profile=target("same-id","local");assert!(f.create(spec.clone(),vec![profile],0).is_err());
    let id=f.create(spec,vec![device],0).unwrap();
    let open=HashSet::from(["same-id".to_string()]);
    let claimed=f.step(now(),&open,&mut rand::rngs::StdRng::seed_from_u64(1));
    assert_eq!(claimed.len(),1,"A device is not a hidden or occupied browser profile");
    assert!(step(&mut f).is_empty());
    let run=claimed[0].plan.run_id.as_ref().unwrap();
    assert!(f.begin(&id,"same-id",run).unwrap());assert!(!f.begin(&id,"same-id",run).unwrap());
    f.cancel(&id).unwrap();
    f.finish(&id,"same-id",run,Outcome::Partial{sites:1,cookies:0,code:"task.deviceAppliedAfterCancel".into()},1).unwrap();
    assert_eq!(f.list[0].history[0].state,"partial","A real completed device effect is not rewritten as cancelled");
}

#[test]
fn device_task_restart_daily_noop_and_browser_compatibility_keep_real_owners() {
    let dir=crate::tmp::TempDir::new("device-task-restart");let path=dir.join("farms.json");
    let old:Target=serde_json::from_value(serde_json::json!({"id":"legacy","name":"Old browser","origin":"local"})).unwrap();
    assert_eq!(old.resource,Resource::Profile);
    let mut spec=once();spec.action=Action::DeviceStop;spec.close_after=false;spec.urls.clear();
    let device=Target{resource:Resource::Device,..target("same-id","local")};
    let mut f=Farms::load(path.clone());let id=f.create(spec.clone(),vec![device.clone()],0).unwrap();
    let work=step(&mut f).remove(0);drop(f);
    let mut f=Farms::load(path);assert!(step(&mut f).is_empty());
    assert_eq!(f.list[0].history[0].state,"interrupted");
    assert!(!f.begin(&id,"same-id",work.plan.run_id.as_deref().unwrap()).unwrap());
    let mut browser=once();browser.request_id=Some(uuid::Uuid::now_v7().to_string());
    f.create(browser,vec![target("same-id","local")],0).unwrap();
    assert_eq!(step(&mut f).len(),1,"Typed device identity does not claim a browser of the same ID");
    spec.once_at_ms=None;spec.days=2;
    let mut invalid=device.clone();invalid.resource=Resource::Profile;
    assert!(f.create(spec.clone(),vec![invalid],0).is_err());
    spec.close_after=true;assert!(f.create(spec,vec![device],0).is_err());
}

#[test]
fn device_and_profile_owners_never_collide_and_cancel_preserves_effects() {
    let dir=crate::tmp::TempDir::new("device-task-owners");
    let mut f=Farms::load(dir.join("farms.json"));
    let mut spec=once();spec.action=Action::DeviceStart;spec.close_after=false;spec.urls.clear();
    let id=f.create(spec,vec![Target{resource:Resource::Device,..target("same-id","local")}],0).unwrap();
    let work=step(&mut f).remove(0);
    f.create(once(),vec![target("same-id","local"),target("device:same-id","local")],0).unwrap();
    assert_eq!(step(&mut f).len(),2,"Resource identity is typed, not a string prefix that a profile ID can collide with");
    f.cancel(&id).unwrap();
    f.finish(&id,"same-id",work.plan.run_id.as_deref().unwrap(),Outcome::Done{sites:1,cookies:0},1).unwrap();
    assert_eq!(f.list[0].history[0].state,"partial");
    assert_eq!(f.list[0].history[0].code.as_deref(),Some("task.deviceAppliedAfterCancel"));
}

#[test]
fn device_daily_noop_counts_once_and_cancelled_waits_do_not_execute() {
    let dir=crate::tmp::TempDir::new("device-task-daily");
    let mut f=Farms::load(dir.join("farms.json"));
    let mut spec=once();spec.action=Action::DeviceStop;spec.close_after=false;spec.urls.clear();spec.once_at_ms=None;spec.days=2;
    let id=f.create(spec,vec![Target{resource:Resource::Device,..target("device","local")}],0).unwrap();
    assert!(step(&mut f).is_empty());
    let at=f.list[0].tracks["device"].sessions[0].at_ms;
    let when=chrono::DateTime::from_timestamp_millis(at as i64).unwrap();
    let work=f.step(when,&HashSet::new(),&mut rand::rngs::StdRng::seed_from_u64(3)).remove(0);
    f.finish(&id,"device",work.plan.run_id.as_deref().unwrap(),Outcome::Skipped{why:"task.deviceAlready".into()},at+1).unwrap();
    assert!(f.step(when+chrono::Duration::seconds(1),&HashSet::new(),&mut rand::rngs::StdRng::seed_from_u64(3)).is_empty());
    assert_eq!(f.list[0].tracks["device"].days_done,1);
    f.cancel(&id).unwrap();
    assert!(f.step(when+chrono::Duration::days(2),&HashSet::new(),&mut rand::rngs::StdRng::seed_from_u64(3)).is_empty());
}

#[test]
fn once_is_persisted_claimed_once_and_run_fenced() {
    let dir = crate::tmp::TempDir::new("task-schedule");
    let mut f = Farms::load(dir.join("farms.json"));
    let id = f.create(once(), vec![target("a", "local")], 0).unwrap();
    let work = step(&mut f).remove(0);
    let run = work.plan.run_id.unwrap();
    assert!(step(&mut f).is_empty());
    assert!(f.begin(&id, "a", &run).unwrap());
    assert!(!f.begin(&id, "a", &run).unwrap());
    assert!(!f
        .finish(
            &id,
            "a",
            "stale",
            Outcome::Done {
                sites: 1,
                cookies: 0
            },
            2
        )
        .unwrap());
    f.finish(
        &id,
        "a",
        &run,
        Outcome::Done {
            sites: 1,
            cookies: 3,
        },
        2,
    )
    .unwrap();
    assert!(!f
        .finish(
            &id,
            "a",
            &run,
            Outcome::Failed {
                error: "task.execute".into()
            },
            3
        )
        .unwrap());
    assert!(step(&mut f).is_empty());
    assert!(f.list[0].finished());
    drop(f.lease.take());
    let again = Farms::load(f.path.clone());
    assert_eq!(again.list[0].history[0].state, "done");
    assert_eq!(again.list[0].tracks["a"].cookies, Some(3));
}
#[test]
fn queue_is_globally_bounded_and_same_environment_is_never_dispatched_twice() {
    let dir = crate::tmp::TempDir::new("task-schedule");
    let mut f = Farms::load(dir.join("farms.json"));
    for _ in 0..2 {
        f.create(
            once(),
            (0..8).map(|n| target(&format!("p{n}"), "local")).collect(),
            0,
        )
        .unwrap();
    }
    let starts = step(&mut f);
    assert_eq!(starts.len(), 6);
    assert_eq!(
        starts
            .iter()
            .map(|w| w.profile_id.clone())
            .collect::<HashSet<_>>()
            .len(),
        6
    );
    assert!(step(&mut f).is_empty());
    let w = &starts[0];
    f.finish(
        w.plan.farm_id.as_deref().unwrap(),
        &w.profile_id,
        w.plan.run_id.as_deref().unwrap(),
        Outcome::Done {
            sites: 1,
            cookies: 0,
        },
        2,
    )
    .unwrap();
    assert_eq!(step(&mut f).len(), 1);
}
#[test]
fn interruption_pauses_without_replay_and_only_explicit_selected_retry_requeues() {
    let dir = crate::tmp::TempDir::new("task-schedule");
    let mut f = Farms::load(dir.join("farms.json"));
    let id = f
        .create(once(), vec![target("a", "local"), target("b", "local")], 0)
        .unwrap();
    let work = step(&mut f);
    let first = work[0].plan.run_id.clone().unwrap();
    f.finish(
        &id,
        &work[1].profile_id,
        work[1].plan.run_id.as_deref().unwrap(),
        Outcome::Done {
            sites: 1,
            cookies: 0,
        },
        2,
    )
    .unwrap();
    drop(f.lease.take());
    let mut f = Farms::load(f.path.clone());
    assert!(f.list[0].paused && f.list[0].review_required);
    assert!(step(&mut f).is_empty());
    assert!(f.pause(&id, false).is_err());
    assert!(f.retry(&id, std::slice::from_ref(&first), false, 2).is_err());
    f.retry(&id, std::slice::from_ref(&first), true, 2).unwrap();
    let retry = step(&mut f);
    assert_eq!(retry.len(), 1);
    assert_eq!(retry[0].profile_id, work[0].profile_id);
    assert_ne!(retry[0].plan.run_id.as_deref(), Some(first.as_str()));
    assert!(!f
        .finish(
            &id,
            &work[0].profile_id,
            &first,
            Outcome::Done {
                sites: 1,
                cookies: 0
            },
            3
        )
        .unwrap());
    assert!(f.list[0]
        .history
        .iter()
        .any(|r| r.id == first && r.state == "interrupted"));
}
#[test]
fn cancel_waits_for_cleanup_blocks_delete_and_does_not_resume() {
    let dir = crate::tmp::TempDir::new("task-schedule");
    let mut f = Farms::load(dir.join("farms.json"));
    let id = f.create(once(), vec![target("a", "local")], 0).unwrap();
    let work = step(&mut f).remove(0);
    let run = work.plan.run_id.unwrap();
    assert_eq!(f.cancel(&id).unwrap(), vec![("a".into(), run.clone())]);
    assert!(f.delete(&id).is_err());
    assert!(f.pause(&id, false).is_err());
    assert!(!f.active(&id, "a", &run));
    f.finish(
        &id,
        "a",
        &run,
        Outcome::Done {
            sites: 1,
            cookies: 0,
        },
        2,
    )
    .unwrap();
    assert_eq!(f.list[0].history[0].state, "cancelled");
    assert!(f.delete(&id).unwrap());
}
#[test]
fn corrupt_or_failed_writes_never_destroy_data_or_dispatch_claims() {
    let dir = crate::tmp::TempDir::new("task-schedule");
    let path = dir.join("farms.json");
    std::fs::write(&path, "invalid preserved bytes").unwrap();
    let mut bad = Farms::load(path.clone());
    assert!(bad.error.is_some());
    assert!(step(&mut bad).is_empty());
    assert!(bad.create(once(), vec![target("a", "local")], 0).is_err());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "invalid preserved bytes"
    );
    drop(bad);
    std::fs::write(&path, "[]").unwrap();
    let mut f = Farms::load(path.clone());
    let id = f.create(once(), vec![target("a", "local")], 0).unwrap();
    let before = std::fs::read(&path).unwrap();
    std::fs::create_dir(path.with_extension("json.tmp")).unwrap();
    assert!(step(&mut f).is_empty());
    assert!(f.error.is_some());
    assert!(f.list[0].history.is_empty());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir(path.with_extension("json.tmp")).unwrap();
    assert!(f.pause(&id, false).unwrap());
    assert_eq!(step(&mut f).len(), 1);
}
#[test]
fn partial_work_never_becomes_success_and_history_is_bounded() {
    let dir = crate::tmp::TempDir::new("task-schedule");
    let mut f = Farms::load(dir.join("farms.json"));
    let id = f.create(once(), vec![target("a", "local")], 0).unwrap();
    for _ in 0..105 {
        let w = step(&mut f).remove(0);
        let run = w.plan.run_id.unwrap();
        let last = warm::Progress {
            run_id: None,
            profile_id: "a".into(),
            name: "a".into(),
            total: 2,
            done: 1,
            current: None,
            cookies_before: 0,
            cookies_now: 1,
            finished: true,
            stopped: false,
            error: Some("SECRET provider body".into()),
            started_at_ms: 0,
        };
        f.report(&id, "a", &run, &last, true).unwrap();
        assert_eq!(f.list[0].history.last().unwrap().state, "partial");
        f.retry(&id, &[run], true, 1).unwrap();
    }
    assert_eq!(f.list[0].history.len(), 100);
    assert!(!std::fs::read_to_string(&f.path).unwrap().contains("SECRET"));
}
#[test]
fn existing_files_load_and_team_claim_competes_with_local_capacity() {
    let dir = crate::tmp::TempDir::new("task-schedule");
    let mut f = Farms::load(dir.join("farms.json"));
    f.create(once(), vec![target("team", "team")], 0).unwrap();
    step(&mut f);
    let id = f.list[0].id.clone();
    let w = f.claim(&id, "team", now(), &HashSet::new()).unwrap();
    assert!(f.claim(&id, "team", now(), &HashSet::new()).is_err());
    assert!(w.plan.run_id.is_some());
    let mut legacy = serde_json::to_value(&f.list).unwrap();
    legacy[0]["spec"].as_object_mut().unwrap().remove("action");
    legacy[0]["spec"]
        .as_object_mut()
        .unwrap()
        .remove("once_at_ms");
    std::fs::write(&f.path, serde_json::to_vec(&legacy).unwrap()).unwrap();
    drop(f.lease.take());
    let again = Farms::load(f.path.clone());
    assert!(again.list[0].review_required);
    assert_eq!(again.list[0].spec.action, Action::Warm);
}

#[test]
fn a_second_daemon_preserves_the_live_owner_and_releases_the_os_lease_on_exit() {
    let dir = crate::tmp::TempDir::new("task-lock");
    let path = dir.join("farms.json");
    let mut owner = Farms::load(path.clone());
    owner.create(once(), vec![target("a", "local")], 0).unwrap();
    step(&mut owner);
    let before = std::fs::read(&path).unwrap();
    let mut other = Farms::load(path.clone());
    assert!(other.error.is_some());
    assert!(step(&mut other).is_empty());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    drop(other);
    drop(owner);
    let resumed = Farms::load(path);
    assert!(resumed.error.is_none());
    assert!(resumed.list[0].review_required);
}

#[test]
fn repaired_corrupt_storage_is_explicitly_reloaded_without_restarting_the_agent() {
    let dir = crate::tmp::TempDir::new("task-reload");
    let path = dir.join("farms.json");
    std::fs::write(&path, "broken").unwrap();
    let mut f = Farms::load(path.clone());
    assert!(f.reload_after_error().is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "broken");
    std::fs::write(&path, "[]").unwrap();
    f.reload_after_error().unwrap();
    assert!(f.error.is_none());
    assert!(f.create(once(), vec![target("a", "local")], 0).is_ok());
}

#[test]
fn request_identity_replays_only_the_same_task_and_survives_restart() {
    let dir = crate::tmp::TempDir::new("task-request");
    let path = dir.join("farms.json");
    let mut f = Farms::load(path.clone());
    let spec = Spec {
        request_id: Some(run_id()),
        ..once()
    };
    let targets = vec![target("a", "local")];
    let id = f.create(spec.clone(), targets.clone(), 1).unwrap();
    assert_eq!(f.create(spec.clone(), targets.clone(), 2).unwrap(), id);
    assert_eq!(f.list.len(), 1);
    assert!(f
        .create(
            Spec {
                name: "Changed".into(),
                ..spec.clone()
            },
            targets.clone(),
            3
        )
        .is_err());
    drop(f);
    let mut f = Farms::load(path);
    assert_eq!(f.create(spec, targets, 4).unwrap(), id);
}

#[test]
fn parseable_but_invalid_saved_schedules_are_preserved_and_never_dispatched() {
    let dir = crate::tmp::TempDir::new("task-invalid");
    let path = dir.join("farms.json");
    let mut f = Farms::load(path.clone());
    f.create(once(), vec![target("a", "local")], 0).unwrap();
    let mut value = serde_json::to_value(&f.list).unwrap();
    drop(f);
    value[0]["spec"]["hours"] = serde_json::json!([24, 24]);
    let bytes = serde_json::to_vec(&value).unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let mut f = Farms::load(path.clone());
    assert!(f.error.is_some());
    assert!(step(&mut f).is_empty());
    assert_eq!(std::fs::read(path).unwrap(), bytes);
}
