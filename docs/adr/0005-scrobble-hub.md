# ADR 0005: chorus is the scrobble hub, with events and listens as two levels

- **Status:** accepted
- **Context:** when every app scrobbles to ListenBrainz or Last.fm by itself, plays are counted twice and the history is
  spread over several services.
- **Decision:**
  - Every app reports to chorus: its own apps send play events, others use the ListenBrainz, Last.fm, OpenSubsonic or
    Jellyfin API.
  - chorus forwards the listens to each user's accounts through an outbox.
  - Raw play events and counted listens are stored separately. The time heard excludes seeks and pauses, and cannot exceed
    the time that has passed.
  - A listen keeps its original text and is linked to a recording with an explained match.
- **Alternatives:** clients that scrobble directly; rejected because of double scrobbles and a divided history.
- **Consequences:** other scrobbling apps have to be pointed at chorus. Last.fm has no call to delete a scrobble, so a listen
  deleted in chorus remains there.
