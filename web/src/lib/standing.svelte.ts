// What kind of account is signed in (`Me.standing`), for the pages and menus that differ (guest.ts).
class Standing {
  guest = $state(false);
}

export const standing = new Standing();
