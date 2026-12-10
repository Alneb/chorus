//! The event loop: one `select!` over the terminal's key stream, the service tasks' events,
//! client-core's streams (player snapshots, Connect, sync, refused commands), a redraw tick
//! (only while something animates) and SIGTERM/SIGHUP. Each turn applies one input to memory
//! and draws once; nothing awaited here can stall on the network or the disk (TUI.md §How it runs).

use std::time::Duration;

use crossterm::event::EventStream;
use futures_util::StreamExt;
use ratatui::DefaultTerminal;
use tokio::signal::unix::{SignalKind, signal};

use crate::app::App;
use crate::services::Inputs;
use crate::ui;

/// Redraws per second while the progress bar moves or a spinner turns.
const TICK: Duration = Duration::from_millis(250);

pub async fn run(terminal: &mut DefaultTerminal, app: &mut App, inputs: &mut Inputs) -> anyhow::Result<()> {
    let mut keys = EventStream::new();
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut term = signal(SignalKind::terminate())?;
    let mut hangup = signal(SignalKind::hangup())?;
    let s = &mut inputs.streams;
    while !app.quit {
        terminal.draw(|f| ui::draw(f, app))?;
        tokio::select! {
            ev = keys.next() => match ev {
                Some(Ok(ev)) => app.on_terminal(&ev),
                Some(Err(e)) => return Err(e.into()),
                None => app.quit = true,
            },
            Some(ev) = inputs.events.recv() => app.on_event(ev),
            Ok(()) = s.snapshots.changed() => app.on_snapshot(s.snapshots.borrow_and_update().clone()),
            Ok(()) = s.connect.changed() => app.on_connect(s.connect.borrow_and_update().clone()),
            Ok(()) = s.sync.changed() => app.on_sync(*s.sync.borrow_and_update()),
            Some(p) = s.problems.recv() => app.say(p),
            _ = tick.tick(), if app.animating() => {}
            _ = term.recv() => app.quit = true,
            _ = hangup.recv() => app.quit = true,
        }
    }
    Ok(())
}
