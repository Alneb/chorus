//! Signs in from a terminal and says whether it worked:
//! `cargo run -p authelia-login --features usb --example sign_in -- https://music.example.com/ ada`

use std::error::Error;
use std::sync::Arc;

use authelia_login::{Authelia, Next, ReqwestHttp};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut given = std::env::args().skip(1);
    let (Some(target), Some(user)) = (given.next(), given.next()) else { return Err("sign_in ADDRESS NAME".into()) };
    let http = Arc::new(ReqwestHttp::new("authelia-login-example/1.0")?);
    let Some(mut login) = Authelia::in_front_of(http, &target).await? else { return Err("no Authelia there".into()) };
    let password = rpassword::prompt_password(format!("Password of {user} at {}: ", login.host()))?;
    let mut next = login.password(&user, &password, false).await?;
    if next == Next::SecondFactor {
        let ways = login.ways().await?;
        #[cfg(feature = "usb")]
        if ways.key {
            next = touch(&mut login).await?;
        }
        next = if next == Next::Done {
            next
        } else if ways.code {
            login.code(&rpassword::prompt_password("Code: ")?).await?
        } else if ways.password {
            login.second_password(&password).await?
        } else {
            return Err("its web page is the way".into());
        };
    }
    let open = next == Next::Done && login.cookie(login.target()).is_some();
    println!("{}", if open { "Signed in." } else { "Not signed in." });
    login.sign_out().await?;
    Ok(())
}

#[cfg(feature = "usb")]
async fn touch(login: &mut Authelia) -> Result<Next, Box<dyn Error>> {
    use authelia_login::{Cancel, KeyNotice, Person, Pin, PinWanted, Usb};

    struct Terminal;

    impl Person for Terminal {
        fn notice(&mut self, notice: KeyNotice) {
            println!("{notice:?}");
        }

        fn pin(&mut self, wanted: PinWanted) -> Option<Pin> {
            let left = wanted.tries_left.map(|it| format!(" ({it} tries left)")).unwrap_or_default();
            let typed = rpassword::prompt_password(format!("PIN{left}, empty to stop: ")).ok()?;
            (!typed.is_empty()).then(|| Pin::new(typed))
        }

        fn account(&mut self, names: &[String]) -> Option<usize> {
            println!("Accounts: {names:?}; the first is taken.");
            Some(0)
        }
    }

    let options = login.key_options().await?;
    // It waits for the person, so not on the runtime's own thread.
    let answer = tokio::task::spawn_blocking(move || options.ask(&Usb, &mut Terminal, &Cancel::new())).await??;
    Ok(login.key(&answer).await?)
}
