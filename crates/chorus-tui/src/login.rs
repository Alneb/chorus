//! `chorus login <server>`: client-core's device login (`login::log_in`), with the code printed
//! on the terminal before the TUI starts.

use chorus_client_core::gate::Gate;
use chorus_client_core::login::{self, LoggedIn, Method, Prompt};

fn show(p: &Prompt) {
    println!("\n  Open {}", p.page);
    println!("  and enter the code   {}", p.code);
    if let Some(c) = &p.complete {
        println!("  (or open {c})");
    }
    println!("\n  Waiting for approval (the code expires in {} min)…", p.expires_in.as_secs() / 60);
}

/// Log in and store the key; returns the server URL as stored.
pub async fn login(
    url: &str,
    gate: Option<Gate>,
    method: Option<Method>,
    name: Option<String>,
) -> anyhow::Result<String> {
    let name = name.unwrap_or_else(|| login::default_device_name("TUI"));
    let LoggedIn { server, user, device, stored_in } = login::log_in(url, gate, method, &name, show).await?;
    println!("\n  Logged in as {user} (device \"{device}\"). Key stored in {}", stored_in.display());
    Ok(server)
}
