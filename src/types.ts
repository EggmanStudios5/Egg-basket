export type ContentKind = "text" | "html" | "image";

export type FilterMode = "all" | "pinned" | "text" | "html" | "image" | "secrets";

export interface ClipboardItemDto {
  id: number;
  content_type: ContentKind;
  preview_text: string;
  masked_preview: string | null;
  full_text: string | null;
  has_html: boolean;
  image_width: number | null;
  image_height: number | null;
  thumbnail_data_url: string | null;
  is_sensitive: boolean;
  secret_kind: string | null;
  is_pinned: boolean;
  created_at: number;
  expires_at: number | null;
}

export interface AppSettings {
  hotkey: string;
  max_history_items: number;
  ocr_enabled: boolean;
  auto_purge_sensitive: boolean;
  secret_purge_minutes: number;
  launch_on_startup: boolean;
  capture_paused: boolean;
}

export interface UpdateSettingsInput {
  hotkey: string;
  max_history_items: number;
  ocr_enabled: boolean;
  auto_purge_sensitive: boolean;
  secret_purge_minutes: number;
  launch_on_startup: boolean;
  capture_paused: boolean;
}
