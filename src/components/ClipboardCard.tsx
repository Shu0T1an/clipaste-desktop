import React, { useMemo, useState } from "react";
import {
  Code2,
  Copy,
  FileText,
  Folder,
  Globe,
  Image as ImageIcon,
  Palette,
  Star,
  Trash2,
} from "lucide-react";
import { mediaUrl } from "../api/tauri";
import type { ClipboardItem } from "../types";
import {
  extractDomain,
  fallbackHeaderColor,
  fileBaseName,
  formatTimestamp,
  isColorDark,
  typeLabel,
} from "../utils/format";

interface ClipboardCardProps {
  item: ClipboardItem;
  index: number;
  selected: boolean;
  searchQuery: string;
  quickPasteModifier: "Alt" | "Ctrl";
  singleClickPaste: boolean;
  onSelect: (id: string) => void;
  onPaste: (id: string, plainText?: boolean) => void;
  onCopyOnly: (id: string) => void;
  onToggleFavorite: (id: string) => void;
  onDelete: (id: string) => void;
}

function renderHighlightedText(text: string, query: string): React.ReactNode {
  const q = query.trim();
  if (!q) return text;
  const escaped = q.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const parts = text.split(new RegExp(`(${escaped})`, "gi"));
  return parts.map((part, idx) =>
    part.toLowerCase() === q.toLowerCase() ? (
      <mark key={idx} className="search-mark">
        {part}
      </mark>
    ) : (
      part
    )
  );
}

const FallbackAppGlyph: React.FC<{ type: ClipboardItem["contentType"] }> = ({ type }) => {
  switch (type) {
    case "image":
      return <ImageIcon size={18} strokeWidth={1.9} color="#4D80E8" />;
    case "link":
      return <Globe size={18} strokeWidth={1.9} color="#D97706" />;
    case "code":
      return <Code2 size={18} strokeWidth={1.9} color="#4F46E5" />;
    case "color":
      return <Palette size={18} strokeWidth={1.9} color="#9333EA" />;
    case "file":
      return <Folder size={18} strokeWidth={1.9} color="#2563EB" />;
    default:
      return <FileText size={18} strokeWidth={1.9} color="#475569" />;
  }
};

export const ClipboardCard: React.FC<ClipboardCardProps> = ({
  item,
  index,
  selected,
  searchQuery,
  quickPasteModifier,
  singleClickPaste,
  onSelect,
  onPaste,
  onCopyOnly,
  onToggleFavorite,
  onDelete,
}) => {
  const [iconError, setIconError] = useState(false);

  const headerColor = item.dominantColorHex || fallbackHeaderColor(item.contentType);
  const iconSrc = useMemo(
    () => (iconError ? null : mediaUrl("icons", item.sourceIconFile)),
    [iconError, item.sourceIconFile]
  );
  const imageSrc = useMemo(
    () => mediaUrl("attachments", item.imageFile),
    [item.imageFile]
  );

  const renderBody = () => {
    if (item.contentType === "image") {
      return (
        <div className="image-stage">
          {imageSrc ? (
            <img
              src={imageSrc}
              alt={item.textPreview}
              className="card-image"
              draggable={false}
            />
          ) : (
            <ImageIcon size={28} className="muted-icon" />
          )}
          {item.imageWidth && item.imageHeight && (
            <span className="image-dim-tag">
              {item.imageWidth} × {item.imageHeight}
            </span>
          )}
        </div>
      );
    }

    if (item.contentType === "color") {
      const literal = (item.plainText || item.textPreview).trim();
      const dark = isColorDark(literal);
      return (
        <div
          className="color-swatch-body"
          style={{
            backgroundColor: literal,
            color: dark ? "#FFFFFF" : "#0F172A",
          }}
        >
          <span className="color-swatch-label">{literal}</span>
        </div>
      );
    }

    if (item.contentType === "link") {
      const fullUrl = (item.plainText || item.textPreview).trim();
      const domain = extractDomain(fullUrl);
      return (
        <div className="link-body">
          <div className="link-pill" title={fullUrl}>
            <Globe size={13} strokeWidth={1.9} className="link-pill-icon" />
            <span className="link-pill-text">{renderHighlightedText(fullUrl, searchQuery)}</span>
          </div>
          <div className="link-domain">{domain}</div>
        </div>
      );
    }

    if (item.contentType === "file" && item.filePaths.length > 0) {
      const primary = item.filePaths[0];
      const name = fileBaseName(primary);
      return (
        <div className="file-body" title={item.filePaths.join("\n")}>
          <div className="file-icon-tile">
            <Folder size={30} strokeWidth={1.6} />
          </div>
          <div className="file-name">{renderHighlightedText(name, searchQuery)}</div>
          <div className="file-path">
            {item.filePaths.length > 1 ? (
              <>
                共 {item.filePaths.length} 个项目 · {renderHighlightedText(primary, searchQuery)}
              </>
            ) : (
              renderHighlightedText(primary, searchQuery)
            )}
          </div>
        </div>
      );
    }

    if (item.contentType === "code") {
      return (
        <pre className="code-preview">
          {renderHighlightedText(item.textPreview, searchQuery)}
        </pre>
      );
    }

    return (
      <div className="text-preview">
        {renderHighlightedText(item.textPreview, searchQuery)}
      </div>
    );
  };

  return (
    <article
      className={`clip-card ${selected ? "selected" : ""}`}
      data-card-id={item.id}
      onClick={(e) => {
        onSelect(item.id);
        if (singleClickPaste) {
          onPaste(item.id, e.shiftKey);
        }
      }}
      onDoubleClick={(e) => {
        if (!singleClickPaste) {
          onPaste(item.id, e.shiftKey);
        }
      }}
      title={`${singleClickPaste ? "单击" : "双击"}或按 Enter 粘贴 · 来源：${item.sourceAppName || "未知应用"}`}
    >
      <div className="card-header" style={{ backgroundColor: headerColor }}>
        <div className="app-icon-badge" title={item.sourceAppName || "未知应用"}>
          {iconSrc ? (
            <img
              src={iconSrc}
              alt={item.sourceAppName || "App"}
              className="app-icon-img"
              draggable={false}
              onError={() => setIconError(true)}
            />
          ) : (
            <FallbackAppGlyph type={item.contentType} />
          )}
        </div>

        <div className="card-header-meta">
          <div className="card-header-title">
            {item.sourceAppName ? `${item.sourceAppName} · ${typeLabel(item.contentType)}` : typeLabel(item.contentType)}
          </div>
          <div className="card-header-time">{formatTimestamp(item.updatedAt)}</div>
        </div>
      </div>

      <div className="card-body">{renderBody()}</div>

      <div className="card-bottom-left">
        <button
          type="button"
          className={`card-mini-btn fav ${item.isFavorite ? "active" : ""}`}
          title={item.isFavorite ? "取消收藏" : "收藏"}
          onClick={(e) => {
            e.stopPropagation();
            onToggleFavorite(item.id);
          }}
        >
          <Star size={12} strokeWidth={2} fill={item.isFavorite ? "currentColor" : "none"} />
        </button>

        <button
          type="button"
          className="card-mini-btn hover-only"
          title="仅复制（不粘贴）"
          onClick={(e) => {
            e.stopPropagation();
            onCopyOnly(item.id);
          }}
        >
          <Copy size={12} strokeWidth={2} />
        </button>

        <button
          type="button"
          className="card-mini-btn hover-only danger"
          title="删除记录 (Delete)"
          onClick={(e) => {
            e.stopPropagation();
            onDelete(item.id);
          }}
        >
          <Trash2 size={12} strokeWidth={2} />
        </button>
      </div>

      {index < 9 && (
        <span className="quick-paste-badge" aria-hidden="true">
          {quickPasteModifier} {index + 1}
        </span>
      )}
    </article>
  );
};
