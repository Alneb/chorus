//! Signs a person in at [Authelia](https://www.authelia.com) from inside a desktop program, without its web page.
//!
//! [`Authelia::in_front_of`] finds the Authelia in front of an address. Then come its steps: [`Authelia::password`], and
//! where that isn't enough [`Authelia::code`] or [`Authelia::key`]. At the end [`Authelia::cookie`] gives what the
//! program sends with its requests, and it reaches the server as a browser does.
//!
//! The library has no screens and no words for people: every step fails with a [`Trouble`] that says what kind of trouble
//! it is. The HTTP client ([`Http`]) and the security key ([`SecurityKeys`]) can be replaced. The feature `usb` brings
#![cfg_attr(feature = "usb", doc = "[`Usb`], for keys on USB.")]
#![cfg_attr(not(feature = "usb"), doc = "`Usb`, for keys on USB.")]
#![warn(missing_docs)]

mod authelia;
mod cookies;
mod http;
mod keys;
mod trouble;
#[cfg(feature = "usb")]
mod usb;

#[cfg(test)]
mod tests;

pub use authelia::{Authelia, Next, Ways};
pub use http::{Http, HttpTrouble, Method, Reply, Request, ReqwestHttp, Response};
pub use keys::{
    Cancel, KeyAnswer, KeyNotice, KeyOptions, KeyQuestion, Person, Pin, PinWanted, SecurityKeys, Signed, Verification,
};
pub use trouble::{KeyTrouble, Trouble};
#[cfg(feature = "usb")]
pub use usb::Usb;
