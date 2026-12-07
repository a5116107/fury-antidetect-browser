// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;
use rand::SeedableRng;

fn spec() -> Spec {
    Spec {
        request_id: None,
        action: Action::Warm,
        workflow: None,
        once_at_ms: None,
        trigger: None,
        close_after: true,
        name: "t".into(),
        urls: (0..20).map(|i| format!("https://s{i}.example/")).collect(),
        days: 3,
        sites_per_day: (5, 8),
        hours: (10, 22),
        dwell_seconds: (8, 25),
        follow_link: false,
        at_once: 2,
        set_stage: true,
    }
}

fn target(id: &str, origin: &str) -> Target {
    Target {
        resource: Resource::Profile,
        id: id.into(),
        name: id.into(),
        origin: origin.into(),
        timezone: Some("Europe/Berlin".into()),
        server: None,
    }
}

fn utc(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

struct Fixture {
    farms: Farms,
    // Drop the schedule before reclaiming the directory it writes into.
    _directory: crate::tmp::TempDir,
}

impl std::ops::Deref for Fixture {
    type Target = Farms;
    fn deref(&self) -> &Farms {
        &self.farms
    }
}

impl std::ops::DerefMut for Fixture {
    fn deref_mut(&mut self) -> &mut Farms {
        &mut self.farms
    }
}

fn farms(targets: Vec<Target>) -> Fixture {
    let directory = crate::tmp::TempDir::new("farm-test");
    let mut f = Farms::load(directory.join("farms.json"));
    f.create(spec(), targets, 0).unwrap();
    Fixture {
        farms: f,
        _directory: directory,
    }
}

#[test]
fn schedule_fixture_reclaims_files_on_normal_exit_and_unwind() {
    for should_unwind in [false, true, false, true] {
        let mut directory = None;
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let fixture = farms(vec![target("a", "local")]);
            let path = fixture.path.parent().unwrap().to_owned();
            assert!(path.join("farms.json").is_file());
            directory = Some(path);
            assert!(!should_unwind, "exercise fixture teardown during unwinding");
        }));
        assert_eq!(outcome.is_err(), should_unwind);
        assert!(
            !directory.unwrap().exists(),
            "Fixture scratch outlived its owner"
        );
    }
    let directory = crate::tmp::TempDir::new("farm-test");
    let path = directory.to_owned();
    let failed_setup = std::panic::catch_unwind(move || {
        let mut schedule = Farms::load(directory.join("farms.json"));
        schedule.create(spec(), Vec::new(), 0).unwrap();
    });
    assert!(failed_setup.is_err());
    assert!(!path.exists(), "Failed setup scratch outlived its owner");
}

#[test]
fn a_day_falls_inside_the_profiles_hours() {
    let mut rng = rand::rngs::StdRng::seed_from_u64(1);
    let zone = Zone::of(Some("Europe/Berlin"));
    // 05:00 UTC is 06:00 in Berlin in winter: before the hours.
    let now = utc("2026-11-10T05:00:00Z");
    for _ in 0..200 {
        let (day, end, sessions) = plan_day(&spec(), &zone, None, now, &mut rng);
        assert_eq!(day.to_string(), "2026-11-10");
        assert_eq!(end, ms(utc("2026-11-10T21:00:00Z")));
        let sites: usize = sessions.iter().map(|s| s.urls.len()).sum();
        assert!((5..=8).contains(&sites), "{sites}");
        assert!((1..=3).contains(&sessions.len()));
        for s in &sessions {
            assert!(s.at_ms >= ms(utc("2026-11-10T09:00:00Z")) && s.at_ms < end);
            assert!(!s.urls.is_empty());
        }
        assert!(sessions.windows(2).all(|w| w[0].at_ms < w[1].at_ms));
    }
}

#[test]
fn a_day_whose_hours_are_over_starts_tomorrow() {
    let mut rng = rand::rngs::StdRng::seed_from_u64(2);
    let zone = Zone::of(Some("Asia/Novosibirsk"));
    // 16:30 UTC is 23:30 in Novosibirsk.
    let (day, _, sessions) = plan_day(&spec(), &zone, None, utc("2026-11-10T16:30:00Z"), &mut rng);
    assert_eq!(day.to_string(), "2026-11-11");
    assert!(sessions[0].at_ms >= ms(utc("2026-11-11T03:00:00Z")));
}

#[test]
fn the_next_day_comes_after_the_last_one() {
    let mut rng = rand::rngs::StdRng::seed_from_u64(3);
    let zone = Zone::of(Some("Europe/Berlin"));
    let last = NaiveDate::from_ymd_opt(2026, 11, 10).unwrap();
    let (day, _, _) = plan_day(
        &spec(),
        &zone,
        Some(last),
        utc("2026-11-10T12:00:00Z"),
        &mut rng,
    );
    assert_eq!(day.to_string(), "2026-11-11");
}

#[test]
fn a_short_list_is_all_visited_and_no_more() {
    let mut rng = rand::rngs::StdRng::seed_from_u64(4);
    let s = Spec {
        urls: vec!["a.example".into(), "b.example".into()],
        ..spec()
    };
    let (_, _, sessions) = plan_day(
        &s,
        &Zone::of(Some("UTC")),
        None,
        utc("2026-11-10T05:00:00Z"),
        &mut rng,
    );
    assert_eq!(sessions.iter().map(|s| s.urls.len()).sum::<usize>(), 2);
}

#[test]
fn local_sessions_start_no_more_than_at_once() {
    let mut rng = rand::rngs::StdRng::seed_from_u64(5);
    let mut f = farms(vec![
        target("a", "local"),
        target("b", "local"),
        target("c", "local"),
    ]);
    let open = HashSet::new();
    f.step(utc("2026-11-10T05:00:00Z"), &open, &mut rng);
    // Late in the hours, everything is due.
    let starts = f.step(utc("2026-11-10T20:59:00Z"), &open, &mut rng);
    assert_eq!(starts.len(), 2);
    assert!(starts
        .iter()
        .all(|s| s.plan.close_after && s.plan.farm_id.is_some()));
    assert!(f
        .step(utc("2026-11-10T20:59:10Z"), &open, &mut rng)
        .is_empty());
}

#[test]
fn a_team_session_waits_for_the_shell_and_is_claimed_once() {
    let mut rng = rand::rngs::StdRng::seed_from_u64(6);
    let mut f = farms(vec![target("t", "team")]);
    let open = HashSet::new();
    f.step(utc("2026-11-10T05:00:00Z"), &open, &mut rng);
    let now = utc("2026-11-10T20:59:00Z");
    assert!(f.step(now, &open, &mut rng).is_empty());
    let due = f.due(now, &open);
    assert_eq!(due.len(), 1);
    let fid = due[0].farm_id.clone();
    let plan = f.claim(&fid, "t", now, &open).unwrap().plan;
    assert_eq!(plan.farm_id.as_deref(), Some(fid.as_str()));
    assert!(f.claim(&fid, "t", now, &open).is_err());
    assert!(f.due(now, &open).is_empty());
}

#[test]
fn an_open_profile_is_left_alone() {
    let mut rng = rand::rngs::StdRng::seed_from_u64(7);
    let mut f = farms(vec![target("a", "local")]);
    let open: HashSet<String> = ["a".to_string()].into();
    f.step(utc("2026-11-10T05:00:00Z"), &open, &mut rng);
    assert!(f
        .step(utc("2026-11-10T20:59:00Z"), &open, &mut rng)
        .is_empty());
    let track = &f.list[0].tracks["a"];
    assert!(track.sessions.iter().all(|s| s.started_ms.is_none()));
}

fn done(n: usize) -> warm::Progress {
    warm::Progress {
        run_id: None,
        profile_id: "a".into(),
        name: "a".into(),
        total: n,
        done: n,
        current: None,
        cookies_before: 0,
        cookies_now: 40,
        finished: true,
        stopped: false,
        error: None,
        started_at_ms: 0,
    }
}

/// Run a local profile through the plan in ten-minute steps, reporting
/// every session done.
#[test]
fn days_are_counted_and_the_stage_is_asked_for_at_the_end() {
    let mut rng = rand::rngs::StdRng::seed_from_u64(8);
    let mut f = farms(vec![target("a", "local")]);
    let fid = f.list[0].id.clone();
    let open = HashSet::new();
    let mut t = utc("2026-11-10T05:00:00Z");
    for _ in 0..(5 * 24 * 60 / 10) {
        for s in f.step(t, &open, &mut rng) {
            f.report(
                &fid,
                &s.profile_id,
                s.plan.run_id.as_deref().unwrap(),
                &done(s.plan.urls.len()),
                true,
            )
            .unwrap();
        }
        t += Duration::minutes(10);
    }
    let track = &f.list[0].tracks["a"];
    assert_eq!(track.days_done, 3);
    assert_eq!(track.last_day.as_deref(), Some("2026-11-12"));
    assert_eq!(track.stage_pending.as_deref(), Some("ready"));
    assert!(track.sites >= 15);
    assert!(f.list[0].finished());
}

#[test]
fn a_day_with_nothing_read_does_not_count() {
    let mut rng = rand::rngs::StdRng::seed_from_u64(9);
    let mut f = farms(vec![target("a", "local")]);
    let fid = f.list[0].id.clone();
    let open = HashSet::new();
    let mut t = utc("2026-11-10T05:00:00Z");
    // Every session fails on the first day.
    while t < utc("2026-11-10T23:00:00Z") {
        for s in f.step(t, &open, &mut rng) {
            f.fail(
                &fid,
                &s.profile_id,
                s.plan.run_id.as_deref().unwrap(),
                "task.launch",
            )
            .unwrap();
        }
        t += Duration::minutes(10);
    }
    f.step(t, &open, &mut rng);
    let track = &f.list[0].tracks["a"];
    assert_eq!(track.days_done, 0);
    assert_eq!(track.day.as_deref(), Some("2026-11-11"));
    assert_eq!(track.last_error.as_deref(), Some("task.launch"));
}

#[test]
fn a_run_in_flight_when_the_agent_stopped_is_failed_on_load() {
    let mut rng = rand::rngs::StdRng::seed_from_u64(10);
    let mut f = farms(vec![target("a", "local")]);
    let open = HashSet::new();
    f.step(utc("2026-11-10T05:00:00Z"), &open, &mut rng);
    assert_eq!(
        f.step(utc("2026-11-10T20:59:00Z"), &open, &mut rng).len(),
        1
    );
    drop(f.lease.take());
    let again = Farms::load(f.path.clone());
    let s = &again.list[0].tracks["a"].sessions[0];
    assert!(matches!(s.ended, Some(Outcome::Interrupted)));
}

#[test]
fn one_profile_is_in_one_plan() {
    let mut f = farms(vec![target("a", "local")]);
    assert!(f.create(spec(), vec![target("a", "local")], 0).is_ok());
    assert!(f.create(spec(), vec![target("b", "local")], 0).is_ok());
}

#[test]
fn a_bad_plan_is_refused() {
    assert!(Spec { days: 0, ..spec() }.check().is_err());
    assert!(Spec {
        sites_per_day: (5, 2),
        ..spec()
    }
    .check()
    .is_err());
    assert!(Spec {
        hours: (22, 10),
        ..spec()
    }
    .check()
    .is_err());
    assert!(Spec {
        urls: vec![" ".into()],
        ..spec()
    }
    .check()
    .is_err());
    assert!(spec().check().is_ok());
}
