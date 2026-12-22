//! The phone's playback service and the core, without the page (docs/design/APP.md §6). The page
//! may sleep while music plays, so the lock screen and the notification talk to Rust directly:
//!
//! * Kotlin → Rust: `Native.ready()` once at launch (keeps the VM and the class, since a thread
//!   Rust starts can't find app classes by name), and `Native.control(action, value)` for each
//!   button of the media session.
//! * Rust → Kotlin: `Native.nowPlaying(…)` whenever what plays changes ([`chorus_client_core::now`]), the cover
//!   as a file of this app; the first time something plays it starts the foreground service.

use std::sync::{Arc, OnceLock};

use chorus_client_core::now::{self, Now, State};
use chorus_client_core::player::Command;
use chorus_domain::time::Position;
use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::sys::jlong;
use jni::{JNIEnv, JavaVM};
use tauri::utils::config::WindowConfig;
use tauri::{AppHandle, WebviewWindowBuilder};

use crate::{Core, Shared};

struct Java {
    vm: JavaVM,
    native: GlobalRef,
}

static JAVA: OnceLock<Java> = OnceLock::new();
static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();

pub fn attach(shared: Arc<Shared>) {
    let _ = SHARED.set(shared);
}

/// The app was opened again while it still ran: swiped away with music on, its process stays and its window
/// doesn't. Android makes a new activity, empty until a window is put in it (the black screen of 0.0.7, owner,
/// 2026-12-17). The core runs on: the new page finds it as the old one left it.
pub fn reopened(app: &AppHandle, activity: i32) {
    let Some(config) = app.config().app.windows.first() else { return };
    // A name of its own (`capabilities/default.json` lets in `main-*`): the old window's may not be free yet.
    let config = WindowConfig { label: format!("main-{}", activity.unsigned_abs()), ..config.clone() };
    let window = WebviewWindowBuilder::from_config(app, &config).and_then(|w| w.activity_id(activity).build());
    match window {
        Ok(_) => tracing::info!(activity, "opened again"),
        Err(e) => tracing::error!(error = %e, "the app could not be opened again"),
    }
}

#[expect(unsafe_code, reason = "Java finds it by this name")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chorus_app_Native_ready<'l>(env: JNIEnv<'l>, class: JClass<'l>) {
    let (Ok(vm), Ok(native)) = (env.get_java_vm(), env.new_global_ref(class)) else {
        tracing::error!("the playback service can't reach Rust");
        return;
    };
    let _ = JAVA.set(Java { vm, native });
}

/// A media-session button: `play`, `pause`, `next`, `previous`, `seek` (to `value` ms), `stop`, or the volume
/// buttons while another device plays (`volume`, to `value` percent). Also `network`: the phone's has changed.
#[expect(unsafe_code, reason = "Java finds it by this name")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chorus_app_Native_control<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    action: JString<'l>,
    value: jlong,
) {
    let Ok(action) = env.get_string(&action).map(String::from) else { return };
    if action == "network" {
        let Some(shared) = SHARED.get().cloned() else { return };
        tauri::async_runtime::spawn(async move {
            if let Some(core) = shared.core().await {
                core.session.network(value != 0);
            }
        });
        return;
    }
    let command = match action.as_str() {
        "play" => Command::Play,
        "pause" => Command::Pause,
        "next" => Command::Next,
        "previous" => Command::Previous,
        "seek" => Command::Seek(Position(u64::try_from(value).unwrap_or(0))),
        "stop" => Command::Stop,
        "volume" => now::volume_of(u64::try_from(value).unwrap_or(0)),
        other => return tracing::warn!(action = other, "unknown media button"),
    };
    let Some(shared) = SHARED.get().cloned() else { return };
    tauri::async_runtime::spawn(async move {
        if let Some(core) = shared.core().await {
            now::control(&core.stage(), command).await;
        }
    });
}

/// Tell the service what plays, for as long as `core` runs.
pub async fn follow(core: Core) {
    now::follow(core.stage(), |now| {
        if let Err(e) = tell(now) {
            tracing::warn!(error = %e, "the playback service didn't take the news");
        }
    })
    .await;
}

fn tell(now: &Now) -> jni::errors::Result<()> {
    let Some(java) = JAVA.get() else { return Ok(()) };
    let mut env = java.vm.attach_current_thread_as_daemon()?;
    // The thread stays attached, so what it makes is let go here and not when it ends.
    env.with_local_frame(10, |env| {
        let title = env.new_string(&now.title)?;
        let artist = env.new_string(&now.artist)?;
        let album = env.new_string(&now.album)?;
        let cover = match now.cover.as_deref().and_then(std::path::Path::to_str) {
            Some(path) => env.new_string(path)?.into(),
            None => JObject::null(),
        };
        let on = match &now.on {
            Some(device) => env.new_string(device)?.into(),
            None => JObject::null(),
        };
        let state = match now.state {
            State::Stopped => 0,
            State::Paused => 1,
            State::Playing => 2,
        };
        let class: &JClass = java.native.as_obj().into();
        env.call_static_method(
            class,
            "nowPlaying",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;IJJLjava/lang/String;I)V",
            &[
                JValue::Object(&title),
                JValue::Object(&artist),
                JValue::Object(&album),
                JValue::Object(&cover),
                JValue::Int(state),
                JValue::Long(i64::try_from(now.position_ms).unwrap_or(0)),
                JValue::Long(i64::try_from(now.duration_ms).unwrap_or(0)),
                JValue::Object(&on),
                JValue::Int(i32::from(now.volume)),
            ],
        )?;
        Ok(())
    })
}
