// Who is signed in, and what kind of account it is (`Me.standing`): a guest has no files here (docs/design/GUESTS.md).
class Standing {
  guest = $state(false);
  user = $state("");
}

export const standing = new Standing();
