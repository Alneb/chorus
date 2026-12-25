// chorus as an app of Android's own, for somebody who opened it in a browser.
export const ANDROID_APP = "https://github.com/Alneb/chorus/releases/latest/download/chorus-kotlin.apk";

/** Whether this browser is on a phone or tablet that can take it: Android 8 or newer. */
export function takesAndroidApp(agent: string): boolean {
  const version = /Android (\d+)/.exec(agent)?.[1];
  // Firefox and Chrome tell a version of their own choice, never one older than the phone's.
  return agent.includes("Android") && (version === undefined || Number(version) >= 8);
}
