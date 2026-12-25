// What a person started last is what plays. A song still being looked for, a radio still being made or a long list
// still being read gives way when something else was started meanwhile.
let last = 0;

/** Something is started now. The answer says whether it still is the last thing started. */
export function begun(): () => boolean {
  const mine = ++last;
  return () => mine === last;
}
