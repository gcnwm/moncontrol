//! NSH 0.11.0 reads accessory startup in nsh-macos-app/lib.rs:141–145 (the policy:
//! nsh-platform-macos/app.rs:205–212). Its window.rs:2345–2366 (`in_background`)
//! caches background mode, so never switch a prohibited application.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Policy {
    Accessory,
    Regular,
}

fn policy(open: bool) -> Policy {
    if open {
        Policy::Regular
    } else {
        Policy::Accessory
    }
}

#[cfg(target_os = "macos")]
pub(crate) use native::*;

#[cfg(target_os = "macos")]
mod native {
    use super::{Policy, policy};
    use nsh_core::prelude::*;
    // NSH 0.11.0 re-exports these bindings in lib.rs:87–89.
    use nsh_platform_macos::{
        objc2::MainThreadMarker,
        objc2_app_kit::{NSApplication, NSApplicationActivationPolicy as Native},
    };

    pub(crate) fn mounted() {
        // WindowState::visible also excludes hidden and minimized windows
        // (nsh-core desktop/window_state.rs:250–253).
        let open = crate::store::store().main_open;
        open.set(true);
        cleanup(move || {
            open.try_set(false);
        });
    }

    pub(crate) fn install(open: Signal<bool>) {
        effect(move || {
            let is_open = open.get();
            let switched = run_on_main_thread(move || {
                let Some(mtm) = MainThreadMarker::new() else {
                    return false;
                };
                let app = NSApplication::sharedApplication(mtm);
                let current = app.activationPolicy();
                let desired = match policy(is_open) {
                    Policy::Regular => Native::Regular,
                    Policy::Accessory => Native::Accessory,
                };
                current != Native::Prohibited
                    && current != desired
                    && app.setActivationPolicy(desired)
            });
            if is_open {
                // Round-trip through the engine so AppKit refreshes the menu
                // on a later main-thread turn, after promotion has completed.
                spawn(async move {
                    if matches!(switched.await, Ok(true)) && open.try_get() == Some(true) {
                        let _ = run_on_main_thread(|| {
                            let Some(mtm) = MainThreadMarker::new() else {
                                return;
                            };
                            let app = NSApplication::sharedApplication(mtm);
                            if app.activationPolicy() == Native::Regular {
                                app.activate();
                            }
                        })
                        .await;
                    }
                });
            }
        });
    }
}

#[test]
fn only_an_open_main_window_needs_the_dock() {
    assert_eq!(policy(false), Policy::Accessory);
    assert_eq!(policy(true), Policy::Regular);
}
