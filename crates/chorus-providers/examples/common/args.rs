//! Argument reading shared by the hand-run tools (examples): a bad argument stops the tool with
//! its message instead of a panic.

/// A tool's result: any error ends it with its message.
pub type Res<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The value after a flag (or a positional argument): `what` names it in the error.
pub fn value(args: &mut impl Iterator<Item = String>, what: &str) -> Res<String> {
    args.next().ok_or_else(|| format!("missing {what}").into())
}
