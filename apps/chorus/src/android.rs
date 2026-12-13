//! The phone's playback service and the core, without the page (docs/design/APP.md §6). The page
//! may sleep while music plays, so the lock screen and the notification talk to Rust directly:
//!
//! * Kotlin → Rust: `Native.ready()` once at launch (keeps the VM and the class, since a thread
//!   Rust starts can't find app classes by name), and `Native.control(action, value)` for each
//!   button of the media session.
//! * Rust → Kotlin: `Native.nowPlaying(…)` whenever what plays changes; the first time something
//!   plays it starts the foreground service.

use std::sync::{Arc, OnceLock};

use chorus_client_core::player::{Command, Snapshot, Transport};
use chorus_domain::id::TrackUid;
use chorus_domain::time::Position;
use jni::objects::{GlobalRef, JClass, JString, JValue};
use jni::sys::jlong;
use jni::{JNIEnv, JavaVM};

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

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chorus_app_Native_ready<'l>(env: JNIEnv<'l>, class: JClass<'l>) {
    let (Ok(vm), Ok(native)) = (env.get_java_vm(), env.new_global_ref(class)) else {
        tracing::error!("the playback service can't reach Rust");
        return;
    };
    let _ = JAVA.set(Java { vm, native });
}

/// A media-session button: `play`, `pause`, `next`, `previous`, `seek` (to `value` ms), `stop`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chorus_app_Native_control<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    action: JString<'l>,
    value: jlong,
) {
    let Ok(action) = env.get_string(&action).map(String::from) else { return };
    let command = match action.as_str() {
        "play" => Command::Play,
        "pause" => Command::Pause,
        "next" => Command::Next,
        "previous" => Command::Previous,
        "seek" => Command::Seek(Position(u64::try_from(value).unwrap_or(0))),
        "stop" => Command::Stop,
        other => return tracing::warn!(action = other, "unknown media button"),
    };
    let Some(shared) = SHARED.get().cloned() else { return };
    tauri::async_runtime::spawn(async move {
        if let Some(core) = shared.core().await {
            core.session.player(command);
        }
    });
}

/// What the notification shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Showing {
    track: Option<TrackUid>,
    title: String,
    artist: String,
    playing: bool,
    position_ms: u64,
    duration_ms: u64,
}

/// Tell the service what plays, for as long as `core` runs.
pub async fn follow(core: Core) {
    let mut snapshots = core.snapshots.clone();
    let mut shown = Showing::default();
    loop {
        let snapshot = snapshots.borrow_and_update().clone();
        let next = showing(&core, &snapshot, &shown).await;
        // The position alone moving on is no news: the service runs its own clock.
        if (next.track, next.playing) != (shown.track, shown.playing)
            || next.position_ms.abs_diff(shown.position_ms) > 3_000
        {
            if let Err(e) = tell(&next) {
                tracing::warn!(error = %e, "the playback service didn't take the news");
            }
        }
        shown = next;
        if snapshots.changed().await.is_err() {
            return;
        }
    }
}

async fn showing(core: &Core, snapshot: &Snapshot, before: &Showing) -> Showing {
    let track = snapshot.current_index().and_then(|i| snapshot.queue.entries().get(i).map(|e| e.track));
    let mut next = Showing {
        track,
        playing: matches!(snapshot.transport, Transport::Playing | Transport::Loading),
        position_ms: snapshot.position_now(core.session.clock.as_ref()).0,
        ..before.clone()
    };
    if track != before.track {
        (next.title, next.artist, next.duration_ms) = match track {
            Some(id) => match core.session.client.api().track(id).await {
                Ok(t) => (t.title, t.artist, t.duration_ms.unwrap_or(0)),
                Err(_) => ("Chorus".into(), String::new(), 0),
            },
            None => (String::new(), String::new(), 0),
        };
    }
    next
}

fn tell(s: &Showing) -> jni::errors::Result<()> {
    let Some(java) = JAVA.get() else { return Ok(()) };
    let mut env = java.vm.attach_current_thread_as_daemon()?;
    let title = env.new_string(&s.title)?;
    let artist = env.new_string(&s.artist)?;
    let class: &JClass = java.native.as_obj().into();
    env.call_static_method(
        class,
        "nowPlaying",
        "(Ljava/lang/String;Ljava/lang/String;ZJJ)V",
        &[
            JValue::Object(&title),
            JValue::Object(&artist),
            JValue::Bool(u8::from(s.playing)),
            JValue::Long(i64::try_from(s.position_ms).unwrap_or(0)),
            JValue::Long(i64::try_from(s.duration_ms).unwrap_or(0)),
        ],
    )?;
    Ok(())
}
