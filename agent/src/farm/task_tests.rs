// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;
use rand::SeedableRng;
fn once() -> Spec {
    Spec {
        request_id: None,
        action: Action::Warm,
        workflow: None,
        once_at_ms: Some(1),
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
    assert!(f.retry(&id, &[first.clone()], false, 2).is_err());
    f.retry(&id, &[first.clone()], true, 2).unwrap();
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
