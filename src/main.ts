import {
  checkOcrAvailable,
  clearHistory,
  deleteItem,
  getSettings,
  hideOverlay,
  listItems,
  ocrItem,
  onClipboardUpdated,
  onOverlayOpened,
  pasteItem,
  purgeSensitive,
  setAutoPurgeSensitive,
} from "./api";
import {
  formatRelativeTime,
  formatRemainingSeconds,
  optionElementId,
  renderClipboardList,
} from "./render";
import type { ClipboardItemDto, FilterMode } from "./types";

const searchInput = document.getElementById("search-input") as HTMLInputElement;
const itemCountEl = document.getElementById("item-count") as HTMLSpanElement;
const listEl = document.getElementById("clipboard-list") as HTMLUListElement;
const emptyStateEl = document.getElementById("empty-state") as HTMLDivElement;
const ocrStatusEl = document.getElementById("ocr-status") as HTMLSpanElement;
const autoPurgeToggle = document.getElementById("auto-purge-toggle") as HTMLInputElement;
const purgeSecretsBtn = document.getElementById("purge-secrets-btn") as HTMLButtonElement;
const clearHistoryBtn = document.getElementById("clear-history-btn") as HTMLButtonElement;
const toastEl = document.getElementById("toast") as HTMLDivElement;
const filterButtons = Array.from(
  document.querySelectorAll<HTMLButtonElement>(".chip[data-filter]")
);

let items: ClipboardItemDto[] = [];
let selectedIndex = 0;
let activeFilter: FilterMode = "all";
let ocrAvailable = false;
let ocrBusyId: number | null = null;
const revealedIds = new Set<number>();
let searchTimer: number | undefined;
let toastTimer: number | undefined;

function showToast(message: string, isError = false): void {
  if (toastTimer !== undefined) {
    window.clearTimeout(toastTimer);
  }
  toastEl.textContent = message;
  toastEl.classList.toggle("is-error", isError);
  toastEl.classList.add("is-visible");
  toastTimer = window.setTimeout(() => {
    toastEl.classList.remove("is-visible");
  }, 2400);
}

function focusSearchInput(): void {
  searchInput.focus();
  searchInput.select();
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
      onSelect: (index) => {
        selectedIndex = index;
        updateSelectionUi();
        searchInput.focus();
      },
      onPaste: (id) => {
        void handlePaste(id);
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
  const query = searchInput.value.trim();
  const kind = activeFilter === "all" || activeFilter === "secrets" ? null : activeFilter;
  const onlySensitive = activeFilter === "secrets";

  try {
    items = await listItems(query.length > 0 ? query : null, kind, onlySensitive);
    render();
  } catch (err) {
    showToast(String(err), true);
  }
}

async function handlePaste(id: number): Promise<void> {
  try {
    await pasteItem(id);
  } catch (err) {
    showToast(String(err), true);
  }
}

async function handleOcr(id: number, pasteAfter: boolean): Promise<void> {
  if (!ocrAvailable) {
    showToast("Tesseract OCR is not installed in PATH.", true);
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

function setupEventListeners(): void {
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

  autoPurgeToggle.addEventListener("change", async () => {
    try {
      const updated = await setAutoPurgeSensitive(autoPurgeToggle.checked);
      autoPurgeToggle.checked = updated.auto_purge_sensitive;
      showToast(
        updated.auto_purge_sensitive
          ? "Sensitive items auto-purge after 10m"
          : "Sensitive auto-purge disabled"
      );
      await refreshItems();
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

  clearHistoryBtn.addEventListener("click", async () => {
    try {
      await clearHistory();
      revealedIds.clear();
      showToast("Clipboard history cleared");
      await refreshItems();
    } catch (err) {
      showToast(String(err), true);
    }
  });

  window.addEventListener("keydown", (event) => {
    const selected = currentSelectedItem();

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
        void handlePaste(selected.id);
      }
      return;
    }

    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "o") {
      if (selected && selected.content_type === "image") {
        event.preventDefault();
        void handleOcr(selected.id, true);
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
    void refreshItems();
  });
}

async function init(): Promise<void> {
  setupEventListeners();

  try {
    const [settings, hasOcr] = await Promise.all([getSettings(), checkOcrAvailable()]);
    autoPurgeToggle.checked = settings.auto_purge_sensitive;
    ocrAvailable = hasOcr;
    ocrStatusEl.hidden = hasOcr;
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

  window.setInterval(updateLiveTimers, 1000);
}

void init();
