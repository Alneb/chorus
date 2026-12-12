//! The event loop: one `select!` over the terminal's events (keys, mouse, resize), the service
//! tasks' events, client-core's streams (player snapshots, Connect, sync, refused commands), a
//! redraw tick (only while something animates) and SIGTERM/SIGHUP. Each turn applies one input
//! to memory and draws once; nothing awaited here can stall on the network or the disk (TUI.md
//! §How it runs).

use std::time::Duration;

use crossterm::event::{DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, EventStream};
use crossterm::execute;
use futures_util::StreamExt;
use ratatui::DefaultTerminal;
use tokio::signal::unix::{SignalKind, signal};

use crate::app::App;
use crate::services::Inputs;
use crate::ui;

/// Redraws per second while the progress bar moves or a spinner turns.
const TICK: Duration = Duration::from_millis(250);

pub async fn run(terminal: &mut DefaultTerminal, app: &mut App, inputs: &mut Inputs) -> anyhow::Result<()> {
    let mut events = EventStream::new();
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut term = signal(SignalKind::terminate())?;
    let mut hangup = signal(SignalKind::hangup())?;
    let mut mouse = None;
    // Pasting a token (or a search) arrives as one event instead of a stream of keys; main
    // turns it off on every way out.
    execute!(std::io::stdout(), EnableBracketedPaste)?;
    let s = &mut inputs.streams;
    while !app.quit {
        // Mouse capture follows the setting (F9 hands the mouse back to the terminal).
        if mouse != Some(app.config.mouse) {
            mouse = Some(app.config.mouse);
            if app.config.mouse {
                execute!(std::io::stdout(), EnableMouseCapture)?;
            } else {
                execute!(std::io::stdout(), DisableMouseCapture)?;
            }
        }
        terminal.draw(|f| ui::draw(f, app))?;
        tokio::select! {
            ev = events.next() => match ev {
                Some(Ok(ev)) => app.on_terminal(&ev),
                Some(Err(e)) => return Err(e.into()),
                None => app.quit = true,
            },
            Some(ev) = inputs.events.recv() => app.on_event(ev),
            Ok(()) = s.snapshots.changed() => app.on_snapshot(s.snapshots.borrow_and_update().clone()),
            Ok(()) = s.connect.changed() => app.on_connect(s.connect.borrow_and_update().clone()),
            Ok(()) = s.sync.changed() => app.on_sync(*s.sync.borrow_and_update()),
            Some(p) = s.problems.recv() => app.say(p),
            _ = tick.tick(), if app.animating() => app.on_tick(),
            _ = term.recv() => app.quit = true,
            _ = hangup.recv() => app.quit = true,
        }
    }
    if mouse == Some(true) {
        execute!(std::io::stdout(), DisableMouseCapture)?;
    }
    Ok(())
}
