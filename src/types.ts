export type ContentKind = "text" | "html" | "image";

export type FilterMode = "all" | "text" | "html" | "image" | "secrets";

export interface ClipboardItemDto {
  id: number;
  content_type: ContentKind;
  preview_text: string;
  full_text: string | null;
  has_html: boolean;
  image_width: number | null;
  image_height: number | null;
  thumbnail_data_url: string | null;
  is_sensitive: boolean;
  secret_kind: string | null;
  created_at: number;
  expires_at: number | null;
}

export interface AppSettings {
  auto_purge_sensitive: boolean;
}
