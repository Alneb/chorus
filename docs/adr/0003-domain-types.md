# ADR 0003: invariants are types in `chorus-domain`

- **Status:** accepted
- **Context:** some mistakes are easy to make and hard to notice: a file name that a phone's file system refuses, a temporary
  error remembered as "no match", an id of the wrong kind.
- **Decision:** `chorus-domain`, a crate without IO or async code, expresses such rules as types, and the other crates take
  these types at their boundaries. The table in
  [ARCHITECTURE](../ARCHITECTURE.md#type-architecture-invalid-states-are-unrepresentable) lists them.
- **Consequences:** constructing a value takes a little more code, and whole classes of mistakes do not compile. Property
  tests cover the constructors that clean their input, such as `SafeName`.
