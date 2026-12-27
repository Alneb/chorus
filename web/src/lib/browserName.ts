/** "Firefox on Linux", for the device list and a report. */
export function browserName(): string {
  const ua = navigator.userAgent;
  const browser = ua.includes("Firefox") ? "Firefox" : ua.includes("Edg/") ? "Edge" : ua.includes("Chrome") ? "Chrome" : "Safari";
  const system = ua.includes("Android")
    ? "Android"
    : /iPhone|iPad/.test(ua)
      ? "iOS"
      : ua.includes("Mac")
        ? "Mac"
        : ua.includes("Windows")
          ? "Windows"
          : "Linux";
  return `${browser} on ${system}`;
}
