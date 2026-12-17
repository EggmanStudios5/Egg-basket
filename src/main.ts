import {
  checkOcrAvailable,
  clearHistory,
  deleteItem,
  exportBackup,
  getSettings,
  hideOverlay,
  importBackup,
  isTauriRuntime,
  listItems,
  ocrItem,
  onCaptureStateChanged,
  onClipboardUpdated,
  onOpenSettings,
  onOverlayOpened,
  onSettingsUpdated,
  pasteItem,
  purgeSensitive,
  quitApp,
  setCapturePaused,
  togglePinItem,
  updateSettings,
} from "./api";
import {
  formatRelativeTime,
  formatRemainingSeconds,
  optionElementId,
  renderClipboardList,
} from "./render";
import type { AppSettings, ClipboardItemDto, FilterMode } from "./types";

const searchInput = document.getElementById("search-input") as HTMLInputElement;
const pausedBadgeBtn = document.getElementById("paused-badge") as HTMLButtonElement;
const itemCountEl = document.getElementById("item-count") as HTMLSpanElement;
const settingsBtn = document.getElementById("settings-btn") as HTMLButtonElement;
const listEl = document.getElementById("clipboard-list") as HTMLUListElement;
const emptyStateEl = document.getElementById("empty-state") as HTMLDivElement;
const ocrStatusEl = document.getElementById("ocr-status") as HTMLSpanElement;
const pauseBtn = document.getElementById("pause-btn") as HTMLButtonElement;
const purgeSecretsBtn = document.getElementById("purge-secrets-btn") as HTMLButtonElement;
const toolbarSettingsBtn = document.getElementById("toolbar-settings-btn") as HTMLButtonElement;
const toastEl = document.getElementById("toast") as HTMLDivElement;
const filterButtons = Array.from(
  document.querySelectorAll<HTMLButtonElement>(".chip[data-filter]")
);

const settingsDialog = document.getElementById("settings-dialog") as HTMLDialogElement;
const settingsCloseBtn = document.getElementById("settings-close-btn") as HTMLButtonElement;
const settingsCancelBtn = document.getElementById("settings-cancel-btn") as HTMLButtonElement;
const settingsForm = document.getElementById("settings-form") as HTMLFormElement;
const settingHotkeyInput = document.getElementById("setting-hotkey") as HTMLInputElement;
const recordHotkeyBtn = document.getElementById("record-hotkey-btn") as HTMLButtonElement;
const resetHotkeyBtn = document.getElementById("reset-hotkey-btn") as HTMLButtonElement;
const settingAutostartInput = document.getElementById("setting-autostart") as HTMLInputElement;
const settingPauseInput = document.getElementById("setting-pause") as HTMLInputElement;
const settingMaxItemsInput = document.getElementById("setting-max-items") as HTMLInputElement;
const settingPurgeMinutesInput = document.getElementById("setting-purge-minutes") as HTMLInputElement;
const settingAutoPurgeInput = document.getElementById("setting-auto-purge") as HTMLInputElement;
const settingOcrEnabledInput = document.getElementById("setting-ocr-enabled") as HTMLInputElement;
const settingOcrAvailabilityEl = document.getElementById("setting-ocr-availability") as HTMLSpanElement;
const exportBackupBtn = document.getElementById("export-backup-btn") as HTMLButtonElement;
const importBackupBtn = document.getElementById("import-backup-btn") as HTMLButtonElement;
const clearHistoryBtn = document.getElementById("clear-history-btn") as HTMLButtonElement;
const clearIncludePinnedInput = document.getElementById("clear-include-pinned") as HTMLInputElement;

let items: ClipboardItemDto[] = [];
let selectedIndex = 0;
let activeFilter: FilterMode = "all";
let ocrAvailable = false;
let recordingHotkey = false;
let currentSettings: AppSettings = {
  hotkey: navigator.platform.toLowerCase().includes("mac") ? "Cmd+Shift+V" : "Ctrl+Shift+V",
  max_history_items: 200,
  ocr_enabled: true,
  auto_purge_sensitive: true,
  secret_purge_minutes: 10,
  launch_on_startup: false,
  capture_paused: false,
};
let ocrBusyId: number | null = null;
const revealedIds = new Set<number>();
let searchTimer: number | undefined;
let toastTimer: number | undefined;

function defaultPlatformHotkey(): string {
  return navigator.platform.toLowerCase().includes("mac") ? "Cmd+Shift+V" : "Ctrl+Shift+V";
}

function showToast(message: string, isError = false): void {
  if (toastTimer !== undefined) {
    window.clearTimeout(toastTimer);
  }
  toastEl.textContent = message;
  toastEl.classList.toggle("is-error", isError);
  toastEl.classList.add("is-visible");
  toastTimer = window.setTimeout(() => {
    toastEl.classList.remove("is-visible");
  }, 2600);
}

function focusSearchInput(): void {
  if (settingsDialog.open) {
    return;
  }
  searchInput.focus();
  searchInput.select();
}

function syncCaptureUi(paused: boolean): void {
  currentSettings.capture_paused = paused;
  pausedBadgeBtn.hidden = !paused;
  pauseBtn.textContent = paused ? "Resume" : "Pause";
  pauseBtn.setAttribute("aria-pressed", paused ? "true" : "false");
  pauseBtn.classList.toggle("is-paused", paused);
  settingPauseInput.checked = paused;
}

function syncOcrBanner(): void {
  if (!currentSettings.ocr_enabled) {
    ocrStatusEl.textContent = "OCR off";
    ocrStatusEl.hidden = false;
  } else if (!ocrAvailable) {
    ocrStatusEl.textContent = "OCR unavailable";
    ocrStatusEl.hidden = false;
  } else {
    ocrStatusEl.hidden = true;
  }

  settingOcrAvailabilityEl.textContent = ocrAvailable
    ? "Tesseract detected in PATH"
    : "Tesseract binary not found in PATH";
}

function applySettingsToUi(settings: AppSettings): void {
  currentSettings = settings;
  settingHotkeyInput.value = settings.hotkey;
  settingAutostartInput.checked = settings.launch_on_startup;
  settingMaxItemsInput.value = String(settings.max_history_items);
  settingPurgeMinutesInput.value = String(settings.secret_purge_minutes);
  settingAutoPurgeInput.checked = settings.auto_purge_sensitive;
  settingOcrEnabledInput.checked = settings.ocr_enabled;
  settingPurgeMinutesInput.disabled = !settings.auto_purge_sensitive;
  syncCaptureUi(settings.capture_paused);
  syncOcrBanner();
}

function currentSelectedItem(): ClipboardItemDto | null {
  if (items.length === 0) {
    return null;
  }
  const clamped = Math.max(0, Math.min(selectedIndex, items.length - 1));
  return items[clamped] ?? null;
}

function updateSelectionUi(): void {
  const rows = Array.from(listEl.children) as HTMLLIElement[];
  rows.forEach((row, index) => {
    const isSelected = index === selectedIndex;
    row.classList.toggle("is-selected", isSelected);
    row.setAttribute("aria-selected", isSelected ? "true" : "false");
  });

  const selected = currentSelectedItem();
  if (selected) {
    searchInput.setAttribute("aria-activedescendant", optionElementId(selected.id));
    const targetRow = rows[selectedIndex];
    targetRow?.scrollIntoView({ block: "nearest" });
  } else {
    searchInput.setAttribute("aria-activedescendant", "");
  }
}

function render(): void {
  if (items.length === 0) {
    selectedIndex = 0;
    listEl.replaceChildren();
    emptyStateEl.hidden = false;
    searchInput.setAttribute("aria-activedescendant", "");
  } else {
    selectedIndex = Math.max(0, Math.min(selectedIndex, items.length - 1));
    emptyStateEl.hidden = true;
    const selected = currentSelectedItem();
    renderClipboardList(listEl, items, {
      selectedId: selected ? selected.id : null,
      revealedIds,
      ocrBusyId,
      ocrAvailable,
      ocrEnabled: currentSettings.ocr_enabled,
      onSelect: (index) => {
        selectedIndex = index;
        updateSelectionUi();
        searchInput.focus();
      },
      onPaste: (id, rawFormatting) => {
        void handlePaste(id, rawFormatting);
      },
      onTogglePin: (id) => {
        void handleTogglePin(id);
      },
      onToggleReveal: (id) => {
        if (revealedIds.has(id)) {
          revealedIds.delete(id);
        } else {
          revealedIds.add(id);
        }
        render();
      },
      onRunOcr: (id) => {
        void handleOcr(id, true);
      },
      onDelete: (id) => {
        void handleDelete(id);
      },
    });
    updateSelectionUi();
  }

  const label = items.length === 1 ? "1 item" : `${items.length} items`;
  itemCountEl.textContent = label;
}

async function refreshItems(): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  const query = searchInput.value.trim();
  const kind =
    activeFilter === "all" || activeFilter === "secrets" || activeFilter === "pinned"
      ? null
      : activeFilter;
  const onlySensitive = activeFilter === "secrets";
  const onlyPinned = activeFilter === "pinned";

  try {
    items = await listItems(
      query.length > 0 ? query : null,
      kind,
      onlySensitive,
      onlyPinned
    );
    render();
  } catch (err) {
    showToast(String(err), true);
  }
}

async function handlePaste(id: number, rawFormatting: boolean): Promise<void> {
  try {
    await pasteItem(id, rawFormatting);
  } catch (err) {
    showToast(String(err), true);
  }
}

async function handleTogglePin(id: number): Promise<void> {
  try {
    const pinned = await togglePinItem(id);
    showToast(pinned ? "Pinned to Egg Basket" : "Unpinned entry");
    await refreshItems();
  } catch (err) {
    showToast(String(err), true);
  }
}

async function handleOcr(id: number, pasteAfter: boolean): Promise<void> {
  if (!currentSettings.ocr_enabled) {
    showToast("Local OCR is disabled in Settings.", true);
    return;
  }
  if (!ocrAvailable) {
    showToast("Tesseract OCR binary not found in PATH.", true);
    return;
  }
  if (ocrBusyId !== null) {
    return;
  }
  ocrBusyId = id;
  render();

  try {
    const text = await ocrItem(id, pasteAfter);
    const preview = text.replace(/\s+/g, " ").slice(0, 48);
    showToast(`OCR copied: ${preview}`);
    await refreshItems();
  } catch (err) {
    showToast(String(err), true);
  } finally {
    ocrBusyId = null;
    render();
  }
}

async function handleDelete(id: number): Promise<void> {
  try {
    await deleteItem(id);
    revealedIds.delete(id);
    await refreshItems();
  } catch (err) {
    showToast(String(err), true);
  }
}

async function openSettingsModal(): Promise<void> {
  try {
    const [latest, hasOcr] = await Promise.all([getSettings(), checkOcrAvailable()]);
    ocrAvailable = hasOcr;
    applySettingsToUi(latest);
  } catch (err) {
    showToast(String(err), true);
  }
  stopHotkeyRecording();
  if (!settingsDialog.open) {
    settingsDialog.showModal();
  }
}

function stopHotkeyRecording(): void {
  recordingHotkey = false;
  recordHotkeyBtn.textContent = "Record";
  recordHotkeyBtn.classList.remove("is-recording");
}

function formatRecordedShortcut(event: KeyboardEvent): string | null {
  const ignoredKeys = new Set(["Control", "Shift", "Alt", "Meta", "CapsLock", "NumLock"]);
  if (ignoredKeys.has(event.key)) {
    return null;
  }

  const parts: string[] = [];
  if (event.ctrlKey) {
    parts.push("Ctrl");
  }
  if (event.metaKey) {
    parts.push("Cmd");
  }
  if (event.altKey) {
    parts.push("Alt");
  }
  if (event.shiftKey) {
    parts.push("Shift");
  }

  if (parts.length === 0) {
    return null;
  }

  let keyToken = "";
  if (event.code.startsWith("Key") && event.code.length === 4) {
    keyToken = event.code.slice(3).toUpperCase();
  } else if (event.code.startsWith("Digit") && event.code.length === 6) {
    keyToken = event.code.slice(5);
  } else if (event.code === "Space" || event.key === " ") {
    keyToken = "Space";
  } else if (/^F([1-9]|1[0-2])$/.test(event.key)) {
    keyToken = event.key;
  } else if (event.key.length === 1) {
    keyToken = event.key.toUpperCase();
  } else {
    const keyMap: Record<string, string> = {
      Enter: "Enter",
      Tab: "Tab",
      Backspace: "Backspace",
      Delete: "Delete",
      Insert: "Insert",
      Home: "Home",
      End: "End",
      PageUp: "PageUp",
      PageDown: "PageDown",
      ArrowUp: "Up",
      ArrowDown: "Down",
      ArrowLeft: "Left",
      ArrowRight: "Right",
    };
    keyToken = keyMap[event.key] ?? "";
  }

  if (!keyToken) {
    return null;
  }

  parts.push(keyToken);
  return parts.join("+");
}

function updateLiveTimers(): void {
  const nowSec = Math.floor(Date.now() / 1000);
  const countdowns = listEl.querySelectorAll<HTMLSpanElement>(".secret-countdown[data-expires-at]");
  countdowns.forEach((el) => {
    const expiresAt = Number(el.dataset.expiresAt);
    if (!Number.isNaN(expiresAt)) {
      const formatted = formatRemainingSeconds(expiresAt, nowSec);
      if (formatted !== null) {
        el.textContent = `Purges in ${formatted}`;
      }
    }
  });

  const ages = listEl.querySelectorAll<HTMLSpanElement>(".clip-age[data-created-at]");
  ages.forEach((el) => {
    const createdAt = Number(el.dataset.createdAt);
    if (!Number.isNaN(createdAt)) {
      el.textContent = formatRelativeTime(createdAt, nowSec);
    }
  });
}

function setFilter(next: FilterMode): void {
  activeFilter = next;
  filterButtons.forEach((btn) => {
    const active = btn.dataset.filter === next;
    btn.setAttribute("aria-pressed", active ? "true" : "false");
  });
  selectedIndex = 0;
  void refreshItems();
  searchInput.focus();
}

function setupDialogLightDismissFallback(): void {
  if ("closedBy" in HTMLDialogElement.prototype) {
    return;
  }
  const outside = (event: PointerEvent, dialog: HTMLDialogElement): boolean => {
    const rect = dialog.getBoundingClientRect();
    return (
      event.clientX < rect.left ||
      event.clientX > rect.right ||
      event.clientY < rect.top ||
      event.clientY > rect.bottom
    );
  };
  let pressedOutside = false;
  settingsDialog.addEventListener("pointerdown", (event) => {
    pressedOutside = outside(event, settingsDialog);
  });
  settingsDialog.addEventListener("pointerup", (event) => {
    if (pressedOutside && outside(event, settingsDialog)) {
      settingsDialog.close();
    }
  });
}

function setupEventListeners(): void {
  setupDialogLightDismissFallback();

  searchInput.addEventListener("input", () => {
    if (searchTimer !== undefined) {
      window.clearTimeout(searchTimer);
    }
    searchTimer = window.setTimeout(() => {
      selectedIndex = 0;
      void refreshItems();
    }, 60);
  });

  filterButtons.forEach((btn) => {
    btn.addEventListener("click", () => {
      const target = btn.dataset.filter as FilterMode | undefined;
      if (target) {
        setFilter(target);
      }
    });
  });

  pausedBadgeBtn.addEventListener("click", async () => {
    try {
      const next = await setCapturePaused(false);
      syncCaptureUi(next);
      showToast("Clipboard capture resumed");
    } catch (err) {
      showToast(String(err), true);
    }
  });

  pauseBtn.addEventListener("click", async () => {
    try {
      const next = await setCapturePaused(!currentSettings.capture_paused);
      syncCaptureUi(next);
      showToast(next ? "Clipboard capture paused" : "Clipboard capture resumed");
    } catch (err) {
      showToast(String(err), true);
    }
  });

  purgeSecretsBtn.addEventListener("click", async () => {
    try {
      const removed = await purgeSensitive();
      showToast(
        removed > 0
          ? `Purged ${removed} sensitive ${removed === 1 ? "item" : "items"}`
          : "No sensitive items to purge"
      );
      await refreshItems();
    } catch (err) {
      showToast(String(err), true);
    }
  });

  settingsBtn.addEventListener("click", () => {
    void openSettingsModal();
  });

  toolbarSettingsBtn.addEventListener("click", () => {
    void openSettingsModal();
  });

  settingsCloseBtn.addEventListener("click", () => {
    settingsDialog.close();
  });

  settingsCancelBtn.addEventListener("click", () => {
    settingsDialog.close();
  });

  settingsDialog.addEventListener("close", () => {
    settingsDialog.returnValue = "";
    stopHotkeyRecording();
  });

  settingAutoPurgeInput.addEventListener("change", () => {
    settingPurgeMinutesInput.disabled = !settingAutoPurgeInput.checked;
  });

  recordHotkeyBtn.addEventListener("click", () => {
    if (recordingHotkey) {
      stopHotkeyRecording();
      return;
    }
    recordingHotkey = true;
    recordHotkeyBtn.textContent = "Press keys...";
    recordHotkeyBtn.classList.add("is-recording");
    settingHotkeyInput.focus();
  });

  resetHotkeyBtn.addEventListener("click", () => {
    stopHotkeyRecording();
    settingHotkeyInput.value = defaultPlatformHotkey();
  });

  settingsForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    const maxItems = Number.parseInt(settingMaxItemsInput.value, 10);
    const purgeMinutes = Number.parseInt(settingPurgeMinutesInput.value, 10);

    try {
      const saved = await updateSettings({
        hotkey: settingHotkeyInput.value.trim() || defaultPlatformHotkey(),
        max_history_items: Number.isNaN(maxItems) ? 200 : maxItems,
        ocr_enabled: settingOcrEnabledInput.checked,
        auto_purge_sensitive: settingAutoPurgeInput.checked,
        secret_purge_minutes: Number.isNaN(purgeMinutes) ? 10 : purgeMinutes,
        launch_on_startup: settingAutostartInput.checked,
        capture_paused: settingPauseInput.checked,
      });
      applySettingsToUi(saved);
      settingsDialog.close();
      showToast("Settings saved");
      await refreshItems();
    } catch (err) {
      showToast(String(err), true);
    }
  });

  exportBackupBtn.addEventListener("click", async () => {
    try {
      const savedPath = await exportBackup();
      if (savedPath) {
        showToast("Backup exported to JSON");
      }
    } catch (err) {
      showToast(String(err), true);
    }
  });

  importBackupBtn.addEventListener("click", async () => {
    try {
      const count = await importBackup();
      if (count !== null) {
        const latest = await getSettings();
        applySettingsToUi(latest);
        showToast(`Imported ${count} ${count === 1 ? "entry" : "entries"}`);
        await refreshItems();
      }
    } catch (err) {
      showToast(String(err), true);
    }
  });

  clearHistoryBtn.addEventListener("click", async () => {
    try {
      const removed = await clearHistory(clearIncludePinnedInput.checked);
      revealedIds.clear();
      showToast(
        removed > 0
          ? `Cleared ${removed} ${removed === 1 ? "entry" : "entries"}`
          : "No entries to clear"
      );
      await refreshItems();
    } catch (err) {
      showToast(String(err), true);
    }
  });

  window.addEventListener("keydown", (event) => {
    if (settingsDialog.open) {
      if (recordingHotkey) {
        event.preventDefault();
        event.stopPropagation();
        if (event.key === "Escape") {
          stopHotkeyRecording();
          return;
        }
        const formatted = formatRecordedShortcut(event);
        if (formatted) {
          settingHotkeyInput.value = formatted;
          stopHotkeyRecording();
        }
      }
      return;
    }

    const selected = currentSelectedItem();

    if ((event.ctrlKey || event.metaKey) && event.key === ",") {
      event.preventDefault();
      void openSettingsModal();
      return;
    }

    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "q") {
      event.preventDefault();
      void quitApp();
      return;
    }

    if (event.key === "ArrowDown") {
      event.preventDefault();
      if (items.length > 0) {
        selectedIndex = (selectedIndex + 1) % items.length;
        updateSelectionUi();
      }
      return;
    }

    if (event.key === "ArrowUp") {
      event.preventDefault();
      if (items.length > 0) {
        selectedIndex = (selectedIndex - 1 + items.length) % items.length;
        updateSelectionUi();
      }
      return;
    }

    if (event.key === "Enter") {
      if (document.activeElement instanceof HTMLButtonElement) {
        return;
      }
      if (selected) {
        event.preventDefault();
        void handlePaste(selected.id, event.shiftKey);
      }
      return;
    }

    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "p") {
      if (selected) {
        event.preventDefault();
        void handleTogglePin(selected.id);
      }
      return;
    }

    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "o") {
      if (selected && selected.content_type === "image") {
        event.preventDefault();
        void handleOcr(selected.id, !event.shiftKey);
      }
      return;
    }

    if (
      event.key === "Delete" ||
      ((event.ctrlKey || event.metaKey) && event.key === "Backspace")
    ) {
      if (
        event.key === "Delete" &&
        document.activeElement === searchInput &&
        searchInput.selectionStart !== searchInput.value.length
      ) {
        return;
      }
      if (selected) {
        event.preventDefault();
        void handleDelete(selected.id);
      }
      return;
    }

    if (event.key === "Escape") {
      event.preventDefault();
      if (searchInput.value.length > 0) {
        searchInput.value = "";
        selectedIndex = 0;
        void refreshItems();
      } else {
        void hideOverlay();
      }
    }
  });

  window.addEventListener("focus", () => {
    focusSearchInput();
    if (isTauriRuntime()) {
      void refreshItems();
    }
  });
}

async function init(): Promise<void> {
  setupEventListeners();

  if (!isTauriRuntime()) {
    const emptyTitleEl = emptyStateEl.querySelector(".empty-title");
    const emptySubtitleEl = emptyStateEl.querySelector(".empty-subtitle");
    if (emptyTitleEl) {
      emptyTitleEl.textContent = "Tauri desktop runtime required";
    }
    if (emptySubtitleEl) {
      emptySubtitleEl.textContent =
        "Launch Egg Basket with 'npm run dev', or open the installed Egg Basket desktop app.";
    }
    emptyStateEl.hidden = false;
    showToast("Open Egg Basket via 'npm run dev' (not directly in a browser).", true);
    return;
  }

  try {
    const [settings, hasOcr] = await Promise.all([getSettings(), checkOcrAvailable()]);
    ocrAvailable = hasOcr;
    applySettingsToUi(settings);
  } catch (err) {
    showToast(String(err), true);
  }

  await refreshItems();
  focusSearchInput();

  await onOverlayOpened(() => {
    focusSearchInput();
    void refreshItems();
  });

  await onClipboardUpdated(() => {
    void refreshItems();
  });

  await onOpenSettings(() => {
    void openSettingsModal();
  });

  await onSettingsUpdated((updated) => {
    applySettingsToUi(updated);
    render();
  });

  await onCaptureStateChanged((paused) => {
    syncCaptureUi(paused);
  });

  window.setInterval(updateLiveTimers, 1000);
}

void init();
