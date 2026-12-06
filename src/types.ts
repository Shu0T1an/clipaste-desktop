export type ContentType = "text" | "link" | "image" | "code" | "color" | "file";

export type FilterScope = "all" | "favorites" | ContentType;

export interface ClipboardItem {
  id: string;
  contentHash: string;
  contentType: ContentType;
  plainText: string | null;
  textPreview: string;
  imageFile: string | null;
  imageWidth: number | null;
  imageHeight: number | null;
  imageByteCount: number | null;
  filePaths: string[];
  sourceAppName: string | null;
  sourceExePath: string | null;
  sourceIconFile: string | null;
  dominantColorHex: string | null;
  isFavorite: boolean;
  createdAt: number;
  updatedAt: number;
}

export interface AppSettings {
  theme: "light" | "dark";
  accentColor: string;
  isPinned: boolean;
  isPaused: boolean;
  hotkey: string;
  quickPasteModifier: "Alt" | "Ctrl";
}

export interface PasteResult {
  pasted: boolean;
  copied: boolean;
  message: string | null;
}

export const ACCENT_PRESETS: ReadonlyArray<{ name: string; hex: string }> = [
  { name: "Blue", hex: "#4D80E8" },
  { name: "Purple", hex: "#7D57E8" },
  { name: "Indigo", hex: "#4066D6" },
  { name: "Cyan", hex: "#40BDD9" },
  { name: "Teal", hex: "#299E8F" },
  { name: "Orange", hex: "#FA871F" },
  { name: "Pink", hex: "#E85994" },
  { name: "Red", hex: "#F55C6E" },
  { name: "Brown", hex: "#B38752" },
  { name: "Gray", hex: "#8C8275" },
];
