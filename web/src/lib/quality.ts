// How good a song is sent.
import type { Schemas } from "./api/client";

export type Quality = Schemas["StreamQuality"]["wifi"];
export const QUALITIES: readonly (readonly [Quality, string])[] = [
  ["original", "As the file is"], ["high", "High, 192 kbps"], ["normal", "Normal, 128 kbps"], ["low", "Low, 64 kbps"],
  ["mp3_high", "MP3, 320 kbps"], ["mp3_normal", "MP3, 192 kbps"], ["mp3_low", "MP3, 128 kbps"],
];
