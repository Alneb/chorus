// A title as two parts for the eye: the song, and in a softer voice what is said of this recording
// ("(Directo Revenidas 2024, Vilaxoán)", " - 2011 Remaster"). The text itself is never changed.
const SAYS = /(?:^|[^\p{L}])(?:live|vivo|directo|directe|direct|concert\p{L}*|konzert|dal|sessions?|sesi[oó]n\p{L}*|remaster\p{L}*|remix|mix|version|versi[oó]n|versione|versió|demo|edit|acoustic|ac[uú]stic\p{L}|acustica|instrumental|unplugged|karaoke|cover|mono|stereo|bonus|deluxe|feat\.?|ft\.?|with|take|outtake|alternate|re-?recorded)(?![\p{L}])/iu;

export function titleParts(title: string): { song: string; said: string } {
  const at = /^(.*\S)(\s*(?:\([^()]*\)|\[[^[\]]*\])|\s+[-–]\s+[^()[\]]+?)\s*$/u.exec(title);
  const [song, said] = [at?.[1], at?.[2]];
  if (song === undefined || said === undefined || !SAYS.test(said)) return { song: title, said: "" };
  // "Song (Live) [Remastered]": both are said of the recording.
  const before = titleParts(song);
  return { song: before.song, said: before.said + said };
}
