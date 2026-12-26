use std::env;
use std::fs;
use std::os::fd::{AsFd, AsRawFd};
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

use wayland_client::protocol::{wl_output, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1, ext_idle_notifier_v1,
};
use wayland_protocols_wlr::output_power_management::v1::client::{
    zwlr_output_power_manager_v1, zwlr_output_power_v1,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum TimerKind {
    Dpms,
    Lock,
    Suspend,
}

struct Config {
    dpms_secs: u64,
    lock_secs: u64,
    suspend_secs: u64,
}

impl Config {
    fn load() -> Self {
        let mut cfg = Self {
            dpms_secs: 300,
            lock_secs: 600,
            suspend_secs: 0,
        };

        let base = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_default()
                    .join(".config")
            });
        if let Ok(txt) = fs::read_to_string(base.join("slickos/idle.conf")) {
            for line in txt.lines() {
                if let Some((k, v)) = line.split_once('=') {
                    if let Ok(val) = v.trim().parse::<u64>() {
                        match k.trim() {
                            "dpms" => cfg.dpms_secs = val,
                            "lock" => cfg.lock_secs = val,
                            "suspend" => cfg.suspend_secs = val,
                            _ => {}
                        }
                    }
                }
            }
        }

        let mut args = env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--dpms" => {
                    if let Some(v) = args.next().and_then(|s| s.parse().ok()) {
                        cfg.dpms_secs = v;
                    }
                }
                "--lock" => {
                    if let Some(v) = args.next().and_then(|s| s.parse().ok()) {
                        cfg.lock_secs = v;
                    }
                }
                "--suspend" => {
                    if let Some(v) = args.next().and_then(|s| s.parse().ok()) {
                        cfg.suspend_secs = v;
                    }
                }
                _ => {}
            }
        }

        cfg
    }
}

struct IdleState {
    seat: Option<wl_seat::WlSeat>,
    idle_notifier: Option<ext_idle_notifier_v1::ExtIdleNotifierV1>,
    power_mgr: Option<zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1>,
    outputs: Vec<wl_output::WlOutput>,
    output_powers: Vec<zwlr_output_power_v1::ZwlrOutputPowerV1>,
    _notifications: Vec<ext_idle_notification_v1::ExtIdleNotificationV1>,
}

impl IdleState {
    fn set_outputs_power(&self, on: bool) {
        let mode = if on {
            zwlr_output_power_v1::Mode::On
        } else {
            zwlr_output_power_v1::Mode::Off
        };
        for p in &self.output_powers {
            p.set_mode(mode);
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for IdleState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "wl_seat" if state.seat.is_none() => {
                    state.seat = Some(registry.bind::<wl_seat::WlSeat, _, _>(
                        name,
                        version.min(7),
                        qh,
                        (),
                    ));
                }
                "ext_idle_notifier_v1" => {
                    state.idle_notifier = Some(
                        registry.bind::<ext_idle_notifier_v1::ExtIdleNotifierV1, _, _>(
                            name,
                            1,
                            qh,
                            (),
                        ),
                    );
                }
                "zwlr_output_power_manager_v1" => {
                    state.power_mgr = Some(
                        registry
                            .bind::<zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1, _, _>(
                                name,
                                1,
                                qh,
                                (),
                            ),
                    );
                }
                "wl_output" => {
                    let out = registry.bind::<wl_output::WlOutput, _, _>(
                        name,
                        version.min(4),
                        qh,
                        (),
                    );
                    if let Some(mgr) = &state.power_mgr {
                        state.output_powers.push(mgr.get_output_power(&out, qh, ()));
                    }
                    state.outputs.push(out);
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for IdleState {
    fn event(
        _: &mut Self,
        _: &wl_seat::WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_output::WlOutput, ()> for IdleState {
    fn event(
        _: &mut Self,
        _: &wl_output::WlOutput,
        _: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ext_idle_notifier_v1::ExtIdleNotifierV1, ()> for IdleState {
    fn event(
        _: &mut Self,
        _: &ext_idle_notifier_v1::ExtIdleNotifierV1,
        _: ext_idle_notifier_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1, ()> for IdleState {
    fn event(
        _: &mut Self,
        _: &zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1,
        _: zwlr_output_power_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwlr_output_power_v1::ZwlrOutputPowerV1, ()> for IdleState {
    fn event(
        _: &mut Self,
        _: &zwlr_output_power_v1::ZwlrOutputPowerV1,
        event: zwlr_output_power_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_output_power_v1::Event::Mode { mode } = event {
            if let WEnum::Value(_) = mode {}
        }
    }
}

impl Dispatch<ext_idle_notification_v1::ExtIdleNotificationV1, TimerKind> for IdleState {
    fn event(
        state: &mut Self,
        _: &ext_idle_notification_v1::ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        kind: &TimerKind,
        conn: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_idle_notification_v1::Event::Idled => match kind {
                TimerKind::Dpms => {
                    state.set_outputs_power(false);
                    let _ = conn.flush();
                }
                TimerKind::Lock => {
                    spawn_lock();
                }
                TimerKind::Suspend => {
                    spawn_lock();
                    let _ = Command::new("systemctl").arg("suspend").spawn();
                }
            },
            ext_idle_notification_v1::Event::Resumed => {
                if *kind == TimerKind::Dpms {
                    state.set_outputs_power(true);
                    let _ = conn.flush();
                }
            }
            _ => {}
        }
    }
}

fn spawn_lock() {
    let runtime_dir = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user/1000".into());
    if PathBuf::from(runtime_dir).join("slick-lock.active").exists() {
        return;
    }
    let _ = Command::new("slick-lock").spawn();
}

fn main() {
    let cfg = Config::load();

    let conn = match Connection::connect_to_env() {
        Ok(c) => Arc::new(c),
        Err(e) => {
            eprintln!("slick-idle: failed to connect to Wayland: {e}");
            std::process::exit(1);
        }
    };

    let display = conn.display();
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();

    let mut state = IdleState {
        seat: None,
        idle_notifier: None,
        power_mgr: None,
        outputs: Vec::new(),
        output_powers: Vec::new(),
        _notifications: Vec::new(),
    };

    display.get_registry(&qh, ());
    if let Err(e) = queue.roundtrip(&mut state) {
        eprintln!("slick-idle: Wayland roundtrip failed: {e}");
        std::process::exit(1);
    }

    // Bind output power for outputs discovered before power_mgr
    if state.output_powers.is_empty() {
        if let Some(mgr) = &state.power_mgr {
            for out in &state.outputs {
                state.output_powers.push(mgr.get_output_power(out, &qh, ()));
            }
        }
    }

    if let (Some(notifier), Some(seat)) = (&state.idle_notifier, &state.seat) {
        if cfg.dpms_secs > 0 {
            let n = notifier.get_idle_notification(
                (cfg.dpms_secs * 1000) as u32,
                seat,
                &qh,
                TimerKind::Dpms,
            );
            state._notifications.push(n);
        }
        if cfg.lock_secs > 0 {
            let n = notifier.get_idle_notification(
                (cfg.lock_secs * 1000) as u32,
                seat,
                &qh,
                TimerKind::Lock,
            );
            state._notifications.push(n);
        }
        if cfg.suspend_secs > 0 {
            let n = notifier.get_idle_notification(
                (cfg.suspend_secs * 1000) as u32,
                seat,
                &qh,
                TimerKind::Suspend,
            );
            state._notifications.push(n);
        }
    } else {
        eprintln!("slick-idle: compositor missing ext_idle_notifier_v1 or wl_seat");
    }

    let _ = conn.flush();

    let state = Arc::new(Mutex::new(state));
    let conn_sleep = Arc::clone(&conn);
    let state_sleep = Arc::clone(&state);

    // Wayland event loop in dedicated thread
    std::thread::spawn(move || {
        let fd = conn.as_fd().as_raw_fd();
        loop {
            while let Some(guard) = queue.prepare_read() {
                let mut pfd = libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                };
                let ret = unsafe { libc::poll(&mut pfd, 1, -1) };
                if ret < 0 {
                    continue;
                }
                if guard.read().is_err() {
                    return;
                }
                break;
            }
            let mut st = state.lock().unwrap();
            if queue.dispatch_pending(&mut *st).is_err() {
                return;
            }
            let _ = conn.flush();
        }
    });

    // Listen to systemd-logind PrepareForSleep on the system D-Bus
    let main_loop = glib::MainLoop::new(None, false);
    if let Ok(sys_bus) = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE) {
        let _sub = sys_bus.signal_subscribe(
            Some("org.freedesktop.login1"),
            Some("org.freedesktop.login1.Manager"),
            Some("PrepareForSleep"),
            Some("/org/freedesktop/login1"),
            None,
            gio::DBusSignalFlags::NONE,
            move |_, _, _, _, _, params| {
                if let Some((going_to_sleep,)) = params.get::<(bool,)>() {
                    if going_to_sleep {
                        spawn_lock();
                    } else if let Ok(st) = state_sleep.lock() {
                        st.set_outputs_power(true);
                        let _ = conn_sleep.flush();
                    }
                }
            },
        );
    }

    // Low-battery notification monitor (checks every 30s)
    start_battery_monitor();

    main_loop.run();
}

fn read_battery() -> Option<(u8, bool)> {
    let entries = fs::read_dir("/sys/class/power_supply").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("BAT") {
            continue;
        }
        let path = entry.path();
        let cap = fs::read_to_string(path.join("capacity"))
            .ok()?
            .trim()
            .parse::<u8>()
            .ok()?;
        let status = fs::read_to_string(path.join("status"))
            .unwrap_or_default()
            .trim()
            .to_string();
        let discharging = status.eq_ignore_ascii_case("Discharging");
        return Some((cap, discharging));
    }
    None
}

fn send_battery_notification(summary: &str, body: &str, urgency: u8) {
    use glib::prelude::ToVariant;
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
        return;
    };
    let hints = glib::VariantDict::new(None);
    hints.insert("urgency", urgency);
    let hints_v = hints.end();
    let params = (
        "SlickOS Power",
        0u32,
        "battery-low-symbolic",
        summary,
        body,
        Vec::<&str>::new(),
        hints_v,
        6000i32,
    );
    let _ = bus.call_sync(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
        "Notify",
        Some(&params.to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        2000,
        gio::Cancellable::NONE,
    );
}

fn start_battery_monitor() {
    use std::cell::Cell;
    use std::rc::Rc;

    let warned_20 = Rc::new(Cell::new(false));
    let warned_10 = Rc::new(Cell::new(false));

    glib::timeout_add_seconds_local(30, move || {
        if let Some((pct, discharging)) = read_battery() {
            if !discharging || pct > 25 {
                warned_20.set(false);
                warned_10.set(false);
            } else if pct <= 10 && !warned_10.get() {
                warned_10.set(true);
                warned_20.set(true);
                send_battery_notification(
                    "Critical Battery",
                    &format!("{pct}% remaining — plug in your charger now."),
                    2,
                );
            } else if pct <= 20 && !warned_20.get() {
                warned_20.set(true);
                send_battery_notification(
                    "Low Battery",
                    &format!("{pct}% remaining — consider plugging in your charger."),
                    1,
                );
            }
        }
        glib::ControlFlow::Continue
    });
}
