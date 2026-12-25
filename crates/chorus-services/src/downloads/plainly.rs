//! Why a download failed, in plain words.

/// As [`plainly`], when it is the disk or the folder.
fn disk_plainly(r: &str) -> Option<(&'static str, &'static str)> {
    let has = |words: &[&str]| words.iter().any(|w| r.contains(w));
    if has(&["reached its space limit"]) {
        Some(("Your library is full.", "Make room, or ask an admin for more; it goes on by itself then."))
    } else if has(&["no space left", "disk full", "quota exceeded"]) {
        Some(("The music disk is full.", "Make room; it goes on by itself then."))
    } else if has(&["no music folder is there", "the download folder is"]) {
        Some((
            "The folder for downloads isn't there.",
            "Check the disk and the download folder in the server's settings.",
        ))
    } else if has(&["permission denied", "read-only file system"]) {
        Some(("chorus may not write to the music folder.", "An admin has to change that on the server."))
    } else if has(&["link out of the music folder", "too many files of that name"]) {
        Some(("Its place in the music folder can't be used.", "Change the folder pattern in the server's settings."))
    } else {
        None
    }
}

/// As [`plainly`], when the service keeps the song from this server, or itself.
fn service_plainly(r: &str) -> Option<(&'static str, &'static str)> {
    const OTHER: &str = "Look for another version of it.";
    const WORDS: [(&[&str], &str, &str); 6] = [
        (
            &["asked it too often", "refuses this server"],
            "The service refuses this server for now: it was asked too often.",
            "It is tried again later. Nothing to do.",
        ),
        (&["paused for a while", "; try again in"], "The service isn't asked for now.", "It goes on by itself."),
        (
            &["confirm your age", "age-restricted", "age restricted", "signed in there"],
            "The service only plays this song to people who are signed in.",
            OTHER,
        ),
        (
            &[
                "not available in your country",
                "geo restrict",
                "geo-restrict",
                "in your location",
                "in the server's country",
            ],
            "The song can't be played in this country.",
            OTHER,
        ),
        (&["lets only its own apps", "drm protected"], "The service lets only its own apps play this song.", OTHER),
        (&["isn't out yet on"], "The song isn't out yet.", "Try again when it is."),
    ];
    if crate::budget::refuses(r) {
        return Some((WORDS[0].1, WORDS[0].2));
    }
    WORDS.iter().find(|(said, ..)| said.iter().any(|w| r.contains(w))).map(|(_, why, then)| (*why, *then))
}

/// Why a download failed in plain words, and what one can do; from the reason written down with it.
pub fn plainly(reason: &str) -> (&'static str, &'static str) {
    let r = reason.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| r.contains(w));
    if let Some(said) = service_plainly(&r) {
        said
    } else if r == "not found" || has(&["video unavailable", "private video", "removed", "nothing plays this song"]) {
        ("The service doesn't have this song any more.", "Look for another version of it.")
    } else if has(&["it is here already"]) {
        ("The library has this song already.", "Remove it from this list.")
    } else if has(&["s long instead of"]) {
        (
            "What came isn't as long as the song: it broke off, or is another recording.",
            "Try again, or look for another version.",
        )
    } else if let Some(said) = disk_plainly(&r) {
        said
    } else if has(&["moved or deleted before a scan"]) {
        ("Its file was moved or deleted before the library knew it.", "Try again.")
    } else if has(&[
        "took too long",
        "timed out",
        "timeout",
        "connection",
        "dns",
        "unavailable",
        "waiting for the extractor",
        "gets no answer from",
        "a problem of its own",
        "nothing right now",
    ]) {
        ("The service didn't answer.", "Try again later.")
    } else if has(&["extractor is failing", "that chorus can't read yet"]) {
        (
            "The service changed something, and chorus can't read it now.",
            "An update usually mends it in a day or two; try again then.",
        )
    } else {
        ("It didn't work.", "Try again, or look for another version.")
    }
}
