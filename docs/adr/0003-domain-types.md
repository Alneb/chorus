# ADR 0003: invariants live in chorus-domain types

- **Status:** accepted (2026-12-08)
- **Context:** the owner's rule: make bugs compile errors. Previous projects hit real bugs that types
  would have prevented. coldstore and tuna had:
  - FAT-unsafe names that silently failed to sync;
  - transient errors cached as "no match";
  - mpv and tuna holding two queues.
- **Decision:** a pure crate, `chorus-domain` (no IO, no async), holds every invariant as a type.
  The full table is in [ARCHITECTURE.md](../ARCHITECTURE.md#type-architecture-invalid-states-are-unrepresentable).
  Other crates take these types at their boundaries (e.g. the encoder takes `LosslessFile`, `place` takes `Approved`).
- **Consequences:** a little ceremony at construction sites, paid for by whole bug classes that cannot happen.
  Property tests (proptest) cover the constructors that sanitise (`SafeName`).
