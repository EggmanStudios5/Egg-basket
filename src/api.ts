import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { AppSettings, ClipboardItemDto, UpdateSettingsInput } from "./types";

export function isTauriRuntime(): boolean {
  return isTauri();
}

export function listItems(
  query: string | null,
  kind: string | null,
  onlySensitive: boolean,
  onlyPinned: boolean
): Promise<ClipboardItemDto[]> {
  return invoke<ClipboardItemDto[]>("list_items", {
    query,
    kind,
    onlySensitive,
    onlyPinned,
  });
}

export function pasteItem(id: number, rawFormatting: boolean): Promise<void> {
  return invoke<void>("paste_item", { id, rawFormatting });
}

export function togglePinItem(id: number): Promise<boolean> {
  return invoke<boolean>("toggle_pin_item", { id });
}

export function ocrItem(id: number, pasteAfter: boolean): Promise<string> {
  return invoke<string>("ocr_item", { id, pasteAfter });
}

export function deleteItem(id: number): Promise<void> {
  return invoke<void>("delete_item", { id });
}

export function clearHistory(includePinned: boolean): Promise<number> {
  return invoke<number>("clear_history", { includePinned });
}

export function purgeSensitive(): Promise<number> {
  return invoke<number>("purge_sensitive");
}

export function getSettings(): Promise<AppSettings> {
  return invoke<AppSettings>("get_settings");
}

export function updateSettings(input: UpdateSettingsInput): Promise<AppSettings> {
  return invoke<AppSettings>("update_settings", { input });
}

export function setCapturePaused(paused: boolean): Promise<boolean> {
  return invoke<boolean>("set_capture_paused", { paused });
}

export function exportBackup(): Promise<string | null> {
  return invoke<string | null>("export_backup");
}

export function importBackup(): Promise<number | null> {
  return invoke<number | null>("import_backup");
}

export function checkOcrAvailable(): Promise<boolean> {
  return invoke<boolean>("check_ocr_available");
}

export function hideOverlay(): Promise<void> {
  return invoke<void>("hide_overlay");
}

export function quitApp(): Promise<void> {
  return invoke<void>("quit_app");
}

export function onOverlayOpened(handler: () => void): Promise<UnlistenFn> {
  return listen("overlay-opened", handler);
}

export function onClipboardUpdated(handler: () => void): Promise<UnlistenFn> {
  return listen("clipboard-updated", handler);
}

export function onOpenSettings(handler: () => void): Promise<UnlistenFn> {
  return listen("open-settings", handler);
}

export function onSettingsUpdated(handler: (settings: AppSettings) => void): Promise<UnlistenFn> {
  return listen<AppSettings>("settings-updated", (event) => handler(event.payload));
}

export function onCaptureStateChanged(handler: (paused: boolean) => void): Promise<UnlistenFn> {
  return listen<boolean>("capture-state-changed", (event) => handler(event.payload));
}
