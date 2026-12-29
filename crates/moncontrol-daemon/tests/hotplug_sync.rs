mod support;
use moncontrol_daemon::{
    DaemonEvent, DaemonHost, HidError, IpcClient, IpcEndpoint, ReminderClearReason, Request, WatchMode,
};
use moncontrol_protocol::{model::ModelId, reminder::ReminderReply};
use std::{sync::mpsc, time::Duration};
use support::*;

fn start(fake: &Fake) -> (DaemonHost, mpsc::Receiver<DaemonEvent>) {
    let (tx, rx) = mpsc::channel();
    let host = DaemonHost::start(config(), fake.clone(), move |event| {
        let _ = tx.send(event);
    })
    .unwrap();
    (host, rx)
}

fn event(rx: &mpsc::Receiver<DaemonEvent>, predicate: impl Fn(&DaemonEvent) -> bool) -> DaemonEvent {
    loop {
        let event = rx.recv_timeout(Duration::from_secs(3)).expect("daemon event");
        if predicate(&event) {
            return event;
        }
    }
}

#[test]
fn short_sync_leaves_the_bus_idle_but_keeps_checking_topology() {
    let fake = Fake::single();
    fake.edit(|s| {
        let d = &mut s.devices[0];
        d.info.model = moncontrol_protocol::model::by_gi_index(110).unwrap().id;
        d.values = vec![0; 11];
        d.status.clear();
        d.hdr = None;
    });
    let (host, _) = start(&fake);
    host.handle().set_watch_mode(WatchMode::Active).unwrap();
    wait(|| fake.counts().1 == 1);
    let lists = fake.counts().0;
    wait(|| fake.counts().0 >= lists + 4);
    assert_eq!(fake.counts().1, 1);
    host.handle().read(None).unwrap();
    assert_eq!(fake.counts().1, 2);
    fake.edit(|s| s.devices[0] = device("replacement"));
    wait(|| fake.counts().1 >= 4);
    host.shutdown();
}

#[test]
fn off_and_background_are_idle_and_stop_active_polling() {
    let fake = Fake::single();
    let (host, _) = start(&fake);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(fake.counts(), (0, 0));
    host.handle().set_watch_mode(WatchMode::Background).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(fake.counts(), (0, 0));
    host.handle().read(None).unwrap();
    host.handle().set_watch_mode(WatchMode::Active).unwrap();
    wait(|| fake.counts().1 >= 2);
    host.handle().set_watch_mode(WatchMode::Background).unwrap();
    let counts = fake.counts();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(fake.counts(), counts);
    host.handle().probe_devices().unwrap();
    host.handle().set_watch_mode(WatchMode::Off).unwrap();
    let counts = fake.counts();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(fake.counts(), counts, "Off cancels queued probes");
}

#[test]
fn attach_detach_and_same_path_serial_swap_are_topology_changes() {
    let fake = Fake::default();
    let (host, rx) = start(&fake);
    assert!(host.handle().read(None).is_err());
    host.handle().set_watch_mode(WatchMode::Active).unwrap();
    fake.edit(|state| state.devices.push(device("one")));
    event(&rx, |event| matches!(event, DaemonEvent::DevicesChanged(devices) if devices.len() == 1));
    fake.edit(|state| state.devices[0].info.serial = Some("two".into()));
    event(
        &rx,
        |event| matches!(event, DaemonEvent::DevicesChanged(devices) if devices[0].serial.as_deref() == Some("two")),
    );
    fake.edit(|state| state.detach_on_read = true);
    event(&rx, |event| matches!(event, DaemonEvent::DevicesChanged(devices) if devices.is_empty()));
}

#[test]
fn osd_values_status_and_hdr_changes_emit_once_per_observation() {
    let fake = Fake::single();
    let (host, rx) = start(&fake);
    host.handle().read(None).unwrap();
    host.handle().set_watch_mode(WatchMode::Active).unwrap();
    fake.edit(|state| state.devices[0].values[72] = 61);
    event(&rx, |event| matches!(event, DaemonEvent::DeviceUpdated(read) if read.values[72] == 61));
    fake.edit(|state| state.devices[0].status[57] ^= 1);
    event(&rx, |event| matches!(event, DaemonEvent::DeviceUpdated(_)));
    fake.edit(|state| {
        state.devices[0].values = report("x24-hdr-on", "values");
        state.devices[0].status = report("x24-hdr-on", "status");
        state.devices[0].hdr = Some(true);
    });
    event(&rx, |event| matches!(event, DaemonEvent::DeviceUpdated(read) if read.hdr == Some(true)));
    assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
}

#[test]
fn transient_attach_busy_backoff_and_bad_hdr_never_publish_a_fabricated_read() {
    let fake = Fake::default();
    let (host, rx) = start(&fake);
    assert!(host.handle().read(None).is_err());
    host.handle().set_watch_mode(WatchMode::Active).unwrap();
    fake.edit(|state| {
        state.devices.push(device("one"));
        state.read_errors.extend([
            HidError::NotFound,
            HidError::Busy,
            HidError::BadResponse { what: "HDR", raw: vec![b'?'] },
        ]);
        state.devices[0].values[72] = 62;
    });
    let observed = event(&rx, |event| matches!(event, DaemonEvent::DeviceUpdated(_)));
    assert!(matches!(observed, DaemonEvent::DeviceUpdated(read) if read.values[72] == 62 && read.hdr == Some(false)));
    let reads = fake.edit(|state| state.reads.clone());
    assert_eq!(reads.len(), 4, "no read may be published before the HDR read succeeds");
    assert!(reads[3].duration_since(reads[2]) >= Duration::from_millis(200), "{reads:?}");
    assert!(rx.try_recv().is_err());
    assert_eq!(fake.edit(|state| state.writes), 0);
}

#[test]
fn background_probe_is_a_bounded_three_enumeration_burst() {
    let fake = Fake::default();
    let (host, rx) = start(&fake);
    host.handle().list().unwrap();
    host.handle().set_watch_mode(WatchMode::Background).unwrap();
    host.handle().probe_devices().unwrap();
    wait(|| fake.counts().0 >= 2);
    fake.edit(|state| state.devices.push(device("one")));
    event(&rx, |event| matches!(event, DaemonEvent::DevicesChanged(_)));
    wait(|| fake.counts().0 == 4);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(fake.counts(), (4, 0));
    let lists = fake.edit(|state| state.lists.clone());
    assert!(lists[2].duration_since(lists[1]) >= Duration::from_millis(15));
    assert!(lists[3].duration_since(lists[1]) >= Duration::from_millis(55));
}

#[test]
fn ipc_read_and_dry_run_do_not_swallow_an_osd_change() {
    // Owner-private socket is inside this worktree; RAII removes it even on failure.
    struct Endpoint(std::path::PathBuf);
    impl Drop for Endpoint {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let dir = Endpoint(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../.ipc9-{}", std::process::id())),
    );
    let endpoint = IpcEndpoint::from_env_value(dir.0.join("s").to_str().unwrap());
    let fake = Fake::single();
    let (tx, rx) = mpsc::channel();
    let host = DaemonHost::start(
        moncontrol_daemon::DaemonConfig { enable_ipc: true, endpoint: Some(endpoint.clone()), ..config() },
        fake.clone(),
        move |event| {
            let _ = tx.send(event);
        },
    )
    .unwrap();
    host.handle().read(None).unwrap();
    host.handle().set_watch_mode(WatchMode::Background).unwrap();
    let mut client = IpcClient::connect(&endpoint).unwrap();
    fake.edit(|state| state.devices[0].values[72] = 63);
    client.request(Request::ReadDevice { path: None }).unwrap();
    event(&rx, |event| matches!(event, DaemonEvent::DeviceUpdated(read) if read.values[72] == 63));
    fake.edit(|state| state.devices[0].values[72] = 64);
    client
        .request(Request::PlanSet {
            path: None,
            expected_serial: None,
            id: "brightness".into(),
            value: 65,
            confirm: false,
            reviewed: None,
            apply: false,
        })
        .unwrap();
    event(&rx, |event| matches!(event, DaemonEvent::DeviceUpdated(read) if read.values[72] == 64));
    fake.edit(|state| state.devices[0].values[72] = 0x30 + 20);
    client
        .request(Request::PlanSet {
            path: None,
            expected_serial: None,
            id: "brightness".into(),
            value: 20,
            confirm: false,
            reviewed: None,
            apply: false,
        })
        .unwrap();
    event(&rx, |event| matches!(event, DaemonEvent::DeviceUpdated(read) if read.values[72] == 0x30 + 20));
    fake.edit(|state| state.devices[0].values[72] = 0x30 + 21);
    host.handle().read(None).unwrap();
    assert!(rx.try_recv().is_err(), "in-process refreshes update the baseline silently");
    fake.edit(|state| state.devices.clear());
    client.request(Request::ListDevices {}).unwrap();
    event(&rx, |event| matches!(event, DaemonEvent::DevicesChanged(devices) if devices.is_empty()));
    assert_eq!(fake.edit(|state| state.writes), 0);
}

#[test]
fn writes_and_panel_protect_reminders_coexist_with_state_watching() {
    let fake = Fake::single();
    let (host, rx) = start(&fake);
    let handle = host.handle();
    handle.read(None).unwrap();
    handle.set_watch_mode(WatchMode::Active).unwrap();
    fake.edit(|state| state.reminder = true);
    handle.set_reminders_enabled(true).unwrap();
    let DaemonEvent::ReminderDue(pending) = event(&rx, |event| matches!(event, DaemonEvent::ReminderDue(_))) else {
        unreachable!()
    };
    handle.plan_set(None, None, "brightness", 69, false, None, true).unwrap();
    event(&rx, |event| matches!(event, DaemonEvent::DeviceUpdated(read) if read.values[72] == 0x30 + 69));
    handle.reply_reminder(pending.id, &pending.device_path, pending.event, ReminderReply::Cancel).unwrap();
    event(&rx, |event| matches!(event, DaemonEvent::ReminderCleared { reason: ReminderClearReason::Replied(_), .. }));
    assert_eq!(fake.edit(|state| (state.writes, state.replies)), (1, 1));
    fake.edit(|state| state.devices[0].values[72] = 70);
    event(&rx, |event| matches!(event, DaemonEvent::DeviceUpdated(read) if read.values[72] == 70));
    fake.edit(|state| state.reminder = true);
    let DaemonEvent::ReminderDue(pending) = event(&rx, |event| matches!(event, DaemonEvent::ReminderDue(_))) else {
        unreachable!()
    };
    fake.edit(|state| state.devices.clear());
    event(
        &rx,
        |event| matches!(event, DaemonEvent::ReminderCleared { id, reason: ReminderClearReason::Disconnected } if *id == pending.id),
    );
    assert_eq!(fake.edit(|state| state.replies), 1, "disconnect clearing never sends a reply");
}

#[test]
fn unstable_list_order_is_not_a_topology_change_and_multiple_devices_are_not_read() {
    let fake = Fake::single();
    fake.edit(|state| {
        let mut other = device("two");
        other.info.path = "/fake/other".into();
        state.devices.push(other);
        state.reverse_order = true;
    });
    let (host, rx) = start(&fake);
    host.handle().list().unwrap();
    host.handle().set_watch_mode(WatchMode::Active).unwrap();
    wait(|| fake.counts().0 >= 5);
    assert!(rx.try_recv().is_err());
    assert_eq!(fake.counts().1, 0);
}

/// Two monitors that share a USB ID, listed as the same candidate until each is opened.
fn two_unidentified(second: Option<ModelId>) -> Fake {
    let fake = Fake::single();
    fake.edit(|state| {
        let mut other = device("two");
        other.info.path = "/fake/other".into();
        state.devices.push(other);
        state.unidentified = [(PATH.into(), Some(ModelId::Mpg271qrQdOledX50)), ("/fake/other".into(), second)].into();
    });
    fake
}

fn listed_models(host: &DaemonHost) -> Vec<ModelId> {
    host.handle().list().unwrap().into_iter().map(|d| d.model).collect()
}

#[test]
fn the_first_list_names_each_monitor_that_shares_a_usb_id() {
    let fake = two_unidentified(Some(ModelId::Mpg341cqrQdOledX36));
    let (host, _) = start(&fake);
    let expected = [ModelId::Mpg271qrQdOledX50, ModelId::Mpg341cqrQdOledX36];
    assert_eq!(listed_models(&host), expected);
    assert_eq!(listed_models(&host), expected);
    assert_eq!(fake.edit(|state| state.identify_opens), 2, "each is opened once");
}

#[test]
fn a_monitor_that_cannot_be_opened_stays_listed_and_leaves_the_others_alone() {
    let fake = two_unidentified(None);
    fake.edit(|state| state.devices.reverse());
    let (host, _) = start(&fake);
    assert_eq!(listed_models(&host), [MODEL, ModelId::Mpg271qrQdOledX50]);
    // It is tried again on the next request.
    fake.edit(|state| state.unidentified.insert("/fake/other".into(), Some(ModelId::Mpg341cqrQdOledX36)));
    assert_eq!(listed_models(&host), [ModelId::Mpg341cqrQdOledX36, ModelId::Mpg271qrQdOledX50]);
}

#[test]
fn only_a_list_request_opens_monitors_to_identify_them() {
    let fake = two_unidentified(Some(ModelId::Mpg341cqrQdOledX36));
    let (host, _) = start(&fake);
    host.handle().set_watch_mode(WatchMode::Active).unwrap();
    host.handle().probe_devices().unwrap();
    assert!(host.handle().read(None).is_err(), "two monitors: one must be named");
    wait(|| fake.counts().0 >= 6);
    assert_eq!(fake.edit(|state| state.identify_opens), 0);
}

#[test]
fn unsupported_reminder_poll_learns_model_once() {
    let fake = Fake::single();
    fake.edit(|s| s.model_on_open = Some(moncontrol_protocol::model::ModelId::Mpg271qrQdOledX50));
    let (host, _) = start(&fake);
    host.handle().set_reminders_enabled(true).unwrap();
    wait(|| fake.counts().0 >= 4);
    assert_eq!(fake.edit(|s| s.polls), 1);
}

#[test]
fn learning_model_preserves_observation_across_topology_change() {
    let fake = Fake::single();
    let model = moncontrol_protocol::model::ModelId::Mpg271qrQdOledX50;
    fake.edit(|s| s.model_on_open = Some(model));
    let (host, rx) = start(&fake);
    host.handle().read(None).unwrap();
    host.handle().set_watch_mode(WatchMode::Active).unwrap();
    wait(|| fake.counts().1 >= 4);
    host.handle().set_watch_mode(WatchMode::Off).unwrap();
    assert!(matches!(rx.try_recv(), Ok(DaemonEvent::DevicesChanged(devices)) if devices[0].model == model));
    assert!(rx.try_recv().is_err());
}
