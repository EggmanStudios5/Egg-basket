import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { AppSettings, ClipboardItemDto } from "./types";

export function listItems(
  query: string | null,
  kind: string | null,
  onlySensitive: boolean
): Promise<ClipboardItemDto[]> {
  return invoke<ClipboardItemDto[]>("list_items", {
    query,
    kind,
    onlySensitive,
  });
}

export function pasteItem(id: number): Promise<void> {
  return invoke<void>("paste_item", { id });
}

export function ocrItem(id: number, pasteAfter: boolean): Promise<string> {
  return invoke<string>("ocr_item", { id, pasteAfter });
}

export function deleteItem(id: number): Promise<void> {
  return invoke<void>("delete_item", { id });
}

export function clearHistory(): Promise<void> {
  return invoke<void>("clear_history");
}

export function purgeSensitive(): Promise<number> {
  return invoke<number>("purge_sensitive");
}

export function getSettings(): Promise<AppSettings> {
  return invoke<AppSettings>("get_settings");
}

export function setAutoPurgeSensitive(enabled: boolean): Promise<AppSettings> {
  return invoke<AppSettings>("set_auto_purge_sensitive", { enabled });
}

export function checkOcrAvailable(): Promise<boolean> {
  return invoke<boolean>("check_ocr_available");
}

export function hideOverlay(): Promise<void> {
  return invoke<void>("hide_overlay");
}

export function onOverlayOpened(handler: () => void): Promise<UnlistenFn> {
  return listen("overlay-opened", handler);
}

export function onClipboardUpdated(handler: () => void): Promise<UnlistenFn> {
  return listen("clipboard-updated", handler);
}
