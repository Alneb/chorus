// Drawn for chorus on a 24-unit grid: strokes unless `fill` is asked for.
export const ICONS = {
  play: "M7 4l13 8-13 8z",
  pause: "M6 4h4v16H6zM14 4h4v16h-4z",
  next: "M5 4l10 8-10 8zM16 4h3v16h-3z",
  previous: "M19 4L9 12l10 8zM5 4h3v16H5z",
  shuffle: "M3 6h4l9 12h5M3 18h4l3-4M13 10l3-4h5M18 3l3 3-3 3M18 15l3 3-3 3",
  repeat: "M4 11V8a3 3 0 0 1 3-3h13M17 2l3 3-3 3M20 13v3a3 3 0 0 1-3 3H4M7 22l-3-3 3-3",
  heart: "M12 20S4 15 4 9a4 4 0 0 1 8-1.5A4 4 0 0 1 20 9c0 6-8 11-8 11z",
  home: "M4 11l8-7 8 7v9h-5v-6H9v6H4z",
  albums: "M4 4h4v16H4zM10 4h4v16h-4zM16 5l4-1 3 15-4 1z",
  artists: "M12 4a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM4.5 20c.8-4 3.8-6 7.5-6s6.7 2 7.5 6",
  songs:
    "M9 17.5V5l10-2v12.5M9 17.5a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0zM19 15.5a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0z",
  history: "M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16zM12 8v4.5l3 2",
  search: "M10.5 4a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13zM15.5 15.5L21 21",
  discover: "M12 4l2.2 5.3L20 10l-4.3 3.8L17 19.5 12 16.5 7 19.5l1.3-5.7L4 10l5.8-.7z",
  volume: "M4 9v6h4l5 4V5L8 9zM16 8a5 5 0 0 1 0 8",
  lyrics: "M4 5h16v11H11l-4 4v-4H4zM8 9h8M8 12.5h5",
  queue: "M4 6h16M4 11h16M4 16h8M16 14l5 3-5 3z",
  device: "M4 5h16v11H4zM9 20h6M12 16v4",
  more: "M5 12h.01M12 12h.01M19 12h.01",
  settings: "M4 7h9M17 7h3M4 17h3M11 17h9M15 4.5v5M9 14.5v5",
  close: "M6 6l12 12M18 6L6 18",
  back: "M15 5l-7 7 7 7",
  list: "M4 6h16M4 12h16M4 18h10",
  plus: "M12 5v14M5 12h14",
  edit: "M4 20l1-4L16 5l3 3L8 19zM14 7l3 3",
  trash: "M5 7h14M9 7V4h6v3M7 7l1 13h8l1-13",
  up: "M12 19V5M6 11l6-6 6 6",
  down: "M12 5v14M6 13l6 6 6-6",
} as const;

export type IconName = keyof typeof ICONS;
