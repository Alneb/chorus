// Who is signed in, and what kind of account it is (`Me.standing`), for the pages and menus that differ (guest.ts).
class Standing {
  guest = $state(false);
  user = $state("");
}

export const standing = new Standing();
