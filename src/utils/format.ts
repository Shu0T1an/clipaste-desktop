import type { ContentType } from "../types";

export function typeLabel(type: ContentType): string {
  switch (type) {
    case "image":
      return "图片";
    case "link":
      return "链接";
    case "code":
      return "代码";
    case "color":
      return "颜色";
    case "file":
      return "文件";
    default:
      return "文本";
  }
}

export function formatTimestamp(epochMs: number): string {
  const date = new Date(epochMs);
  const now = new Date();
  const hh = String(date.getHours()).padStart(2, "0");
  const mm = String(date.getMinutes()).padStart(2, "0");

  const sameDay =
    date.getFullYear() === now.getFullYear() &&
    date.getMonth() === now.getMonth() &&
    date.getDate() === now.getDate();
  if (sameDay) {
    return `今天 ${hh}:${mm}`;
  }

  const yesterday = new Date(now);
  yesterday.setDate(now.getDate() - 1);
  const isYesterday =
    date.getFullYear() === yesterday.getFullYear() &&
    date.getMonth() === yesterday.getMonth() &&
    date.getDate() === yesterday.getDate();
  if (isYesterday) {
    return `昨天 ${hh}:${mm}`;
  }

  const mo = String(date.getMonth() + 1).padStart(2, "0");
  const dd = String(date.getDate()).padStart(2, "0");
  return `${mo}-${dd} ${hh}:${mm}`;
}

export function extractDomain(urlStr: string): string {
  try {
    const parsed = new URL(urlStr.trim());
    return parsed.hostname;
  } catch {
    return urlStr.trim();
  }
}

export function fileBaseName(fullPath: string): string {
  const normalized = fullPath.replace(/\\/g, "/");
  const parts = normalized.split("/").filter(Boolean);
  return parts[parts.length - 1] || fullPath;
}

/** Return true if a CSS color string is dark enough to warrant white foreground text. */
export function isColorDark(colorStr: string): boolean {
  const s = colorStr.trim();
  let r = 128;
  let g = 128;
  let b = 128;

  if (s.startsWith("#")) {
    const hex = s.slice(1);
    if (hex.length === 3 || hex.length === 4) {
      r = parseInt(hex[0] + hex[0], 16);
      g = parseInt(hex[1] + hex[1], 16);
      b = parseInt(hex[2] + hex[2], 16);
    } else if (hex.length === 6 || hex.length === 8) {
      r = parseInt(hex.slice(0, 2), 16);
      g = parseInt(hex.slice(2, 4), 16);
      b = parseInt(hex.slice(4, 6), 16);
    }
  } else {
    const nums = s.match(/\d+/g);
    if (nums && nums.length >= 3) {
      r = Number(nums[0]);
      g = Number(nums[1]);
      b = Number(nums[2]);
    }
  }

  const luma = 0.299 * r + 0.587 * g + 0.114 * b;
  return luma < 150;
}

export function fallbackHeaderColor(type: ContentType): string {
  switch (type) {
    case "image":
      return "#8FB3F8";
    case "link":
      return "#F5B90A";
    case "code":
      return "#5C7BF2";
    case "color":
      return "#9B61F5";
    case "file":
      return "#4D80E8";
    default:
      return "#525866";
  }
}
