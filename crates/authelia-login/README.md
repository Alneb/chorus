# authelia-login

Signs a person in at [Authelia](https://www.authelia.com) from inside a desktop program, without its web page. The program
gets the session's cookie and sends it with its requests, so it reaches a server behind Authelia as a browser does.

It has no screens and no words for people: every step fails with a typed error, and the program says it in its own way.
It isn't tied to any one program.

**It hasn't been tried with a real security key, nor against a real Authelia.** Its tests use a made-up Authelia on
127.0.0.1 and made-up keys.

| It does | It leaves to the web page |
|---|---|
| Finds the Authelia in front of an address | Duo pushes and recovery codes |
| Name and password, "remember me" | Changing or resetting a password |
| One-time codes | Registering a key or an authenticator app |
| Security keys on USB, as second step or in place of the password | Keys over NFC or Bluetooth, and passkeys on a phone |

## Use it

```rust,ignore
use authelia_login::{Authelia, Cancel, Next, ReqwestHttp, Usb};

let http = Arc::new(ReqwestHttp::new("example/1.0")?); // your program's name
let Some(mut login) = Authelia::in_front_of(http, "https://music.example.com/").await? else {
    return Ok(()); // nothing there, or another gate
};
let mut next = login.password(user, password, true).await?;
if next == Next::SecondFactor {
    let ways = login.ways().await?;
    next = if ways.key {
        let options = login.key_options().await?;
        // Blocks until the key is touched. `person` is yours: it shows "touch your key" and asks for the PIN.
        let answer = spawn_blocking(move || options.ask(&Usb, &mut person, &cancel)).await??;
        login.key(&answer).await?
    } else {
        login.code(typed).await?
    };
}
if next == Next::Done {
    let cookie = login.cookie("https://music.example.com/"); // for the header `Cookie`
}
```

[examples/sign_in.rs](examples/sign_in.rs) is a whole program for a terminal.

The steps are async. `ReqwestHttp` needs a tokio runtime and trusts the certificates of the public web. For your own HTTP
client, or an Authelia with a certificate of your own, implement `Http`: one function that sends one request.

When the server answers with the login again, the session has ended: sign in anew.

## Security keys

The feature `usb` brings `Usb`; it is off by default, and without it no USB code is built.

`options.ask` takes your `Person`, whose three functions are called while it waits:

- `notice`: a key is looked for, touch it, touch one of several, the finger wasn't recognised.
- `pin`: the PIN is wanted; whether the last one was wrong, and how many tries are left. The key only says that after a
  wrong one.
- `account`: which account, where a passkey holds several.

`Cancel::cancel` ends it from any thread. The other ends are kinds of `KeyTrouble`: no key known here, timed out, blocked
until it is plugged in again, PIN blocked, and so on. Without a key plugged in, it waits for one until the time is over.

On Linux, building with `usb` needs `pkg-config` and libudev's headers (`systemd-devel` on Fedora, `libudev-dev` on Debian),
and running needs `libudev.so.1`. The person must be allowed to open the key's `/dev/hidraw` file; the usual desktop systems
arrange that. A sandbox has to let the program at those files and at udev's.

For the system's own dialog in place of USB, implement `SecurityKeys`, or hand `options.json()` over and read the answer with
`answer.parse::<KeyAnswer>()`.

### Why Mozilla's `authenticator`

Two libraries were compared by reading them:

| | `authenticator` 0.5.0 (MPL-2.0) | `ctap-hid-fido2` 3.6.1 (MIT) |
|---|---|---|
| PIN | Asks when the key wants it; tells the tries left after a wrong one | The program must know beforehand; the tries can be asked at any time |
| Cancelling | Yes, and the key stops blinking | Not from outside: its function for that is private |
| Several keys | All blink, and the touched one is used | The program must pick one |
| Keys that count | Found without a touch first, in parts a key can take | Handed to the key as they are |
| Old U2F keys | Yes | Can't sign |
| Errors | Typed | Text |
| What is signed | Takes the hash | Hashes what it is given, so it would take the text |
| Output | Debug messages through `log` | Prints "touch" to standard output unless told not to |
| System libraries on Linux | libudev | libudev |
| Known problems | `serde_cbor` is unmaintained (RUSTSEC-2021-0127) | None; it needs a newer Rust (1.89) |

Cancelling, several keys, old keys and typed errors decided it. Firefox uses the same library.

## What keeps it safe

- A password goes only over https. Plain http works only when the server itself is on plain http, as on a test network.
- A key is asked in the name of the address Authelia was found at, never of one a server or the program names, and only for
  that site's own keys.
- The cookie is only given for addresses Authelia set it for. It opens everything the person can reach there, so store it as
  you would a password and send it nowhere else.
- Passwords, codes, PINs, cookies and signatures show in no `Debug` output and no error. `authenticator` would write hashes of
  the PIN and signatures to a log at `debug` and `trace`; while a logger takes those, `Usb` asks nothing and fails with
  `KeyTrouble::LogsSecrets`. Keep `authenticator` at `info`.
- It doesn't wipe passwords and PINs from memory.
- Show `login.host()` before a password is typed: the server decides where the login is.

## Which Authelia

It speaks the API of Authelia's own web page, which Authelia doesn't promise to keep. It does the same as a library for
Android that was read against 4.39.28 and the development version of 24 December 2026.
