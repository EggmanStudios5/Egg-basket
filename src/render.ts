import type { ClipboardItemDto } from "./types";

export interface RenderCallbacks {
  selectedId: number | null;
  revealedIds: Set<number>;
  ocrBusyId: number | null;
  ocrAvailable: boolean;
  ocrEnabled: boolean;
  onSelect: (index: number) => void;
  onPaste: (id: number, rawFormatting: boolean) => void;
  onTogglePin: (id: number) => void;
  onToggleReveal: (id: number) => void;
  onRunOcr: (id: number) => void;
  onDelete: (id: number) => void;
}

export function optionElementId(id: number): string {
  return `clip-option-${id}`;
}

export function formatRemainingSeconds(expiresAt: number | null, nowSec: number): string | null {
  if (expiresAt === null) {
    return null;
  }
  const diff = Math.max(0, expiresAt - nowSec);
  const mins = Math.floor(diff / 60);
  const secs = diff % 60;
  return `${mins}m ${secs.toString().padStart(2, "0")}s`;
}

export function formatRelativeTime(createdAt: number, nowSec: number): string {
  const diff = Math.max(0, nowSec - createdAt);
  if (diff < 60) {
    return `${diff}s`;
  }
  if (diff < 3600) {
    return `${Math.floor(diff / 60)}m`;
  }
  if (diff < 86400) {
    return `${Math.floor(diff / 3600)}h`;
  }
  return `${Math.floor(diff / 86400)}d`;
}

function maskSecretText(text: string): string {
  const compact = text.replace(/\s+/g, " ").trim();
  if (compact.length <= 10) {
    return "•".repeat(Math.max(6, compact.length));
  }
  const head = compact.slice(0, 5);
  const tail = compact.slice(-4);
  return `${head}••••••••${tail}`;
}

export function renderClipboardList(
  listEl: HTMLUListElement,
  items: ClipboardItemDto[],
  callbacks: RenderCallbacks
): void {
  const fragment = document.createDocumentFragment();
  const nowSec = Math.floor(Date.now() / 1000);

  items.forEach((item, index) => {
    const isSelected = item.id === callbacks.selectedId;
    const isRevealed = callbacks.revealedIds.has(item.id);
    const isOcrBusy = callbacks.ocrBusyId === item.id;

    const li = document.createElement("li");
    li.id = optionElementId(item.id);
    li.className = "clip-item";
    if (index >= 12) {
      li.classList.add("clip-item-deferred");
    }
    if (isSelected) {
      li.classList.add("is-selected");
    }
    if (item.is_sensitive) {
      li.classList.add("is-sensitive");
    }
    if (item.is_pinned) {
      li.classList.add("is-pinned");
    }
    li.setAttribute("role", "option");
    li.setAttribute("aria-selected", isSelected ? "true" : "false");
    li.dataset.id = String(item.id);

    li.addEventListener("click", () => {
      callbacks.onSelect(index);
    });
    li.addEventListener("dblclick", (event) => {
      callbacks.onPaste(item.id, event.shiftKey);
    });

    const badge = document.createElement("span");
    badge.className = `kind-badge kind-${item.content_type}`;
    badge.textContent = item.content_type === "image" ? "IMG" : item.content_type.toUpperCase();
    if (item.content_type === "html") {
      badge.title = "Enter: Plain text · Shift+Enter: Raw HTML";
    }
    li.appendChild(badge);

    const body = document.createElement("div");
    body.className = "clip-body";

    if (item.content_type === "image") {
      const imageRow = document.createElement("div");
      imageRow.className = "image-preview-row";

      if (item.thumbnail_data_url) {
        const img = document.createElement("img");
        img.className = "clip-thumb";
        img.src = item.thumbnail_data_url;
        img.alt = "Clipboard image preview";
        imageRow.appendChild(img);
      }

      const metaCol = document.createElement("div");
      metaCol.className = "image-meta";

      const title = document.createElement("div");
      title.className = "clip-preview";
      title.textContent = item.preview_text;
      metaCol.appendChild(title);

      if (item.image_width && item.image_height) {
        const dims = document.createElement("div");
        dims.className = "clip-submeta";
        dims.textContent = `${item.image_width} × ${item.image_height} px`;
        metaCol.appendChild(dims);
      }

      imageRow.appendChild(metaCol);
      body.appendChild(imageRow);
    } else {
      const textEl = document.createElement("div");
      textEl.className = "clip-preview";
      if (item.is_sensitive && !isRevealed) {
        textEl.classList.add("is-masked");
        textEl.textContent = item.masked_preview ?? maskSecretText(item.full_text ?? item.preview_text);
      } else {
        textEl.textContent = item.preview_text;
      }
      body.appendChild(textEl);

      if (item.is_sensitive || item.is_pinned) {
        const metaRow = document.createElement("div");
        metaRow.className = "secret-row";

        if (item.is_pinned) {
          const pinPill = document.createElement("span");
          pinPill.className = "pin-badge";
          pinPill.textContent = "PINNED";
          metaRow.appendChild(pinPill);
        }

        if (item.is_sensitive) {
          const secretPill = document.createElement("span");
          secretPill.className = "secret-badge";
          secretPill.textContent = `SECRET · ${item.secret_kind ?? "Credential"}`;
          metaRow.appendChild(secretPill);

          if (item.is_pinned) {
            const protectedEl = document.createElement("span");
            protectedEl.className = "clip-submeta";
            protectedEl.textContent = "Pinned · Protected";
            metaRow.appendChild(protectedEl);
          } else {
            const countdownText = formatRemainingSeconds(item.expires_at, nowSec);
            if (countdownText !== null) {
              const timerEl = document.createElement("span");
              timerEl.className = "secret-countdown";
              timerEl.dataset.expiresAt = String(item.expires_at);
              timerEl.textContent = `Purges in ${countdownText}`;
              metaRow.appendChild(timerEl);
            }
          }
        }

        body.appendChild(metaRow);
      }
    }

    if (item.content_type === "image" && item.is_pinned) {
      const metaRow = document.createElement("div");
      metaRow.className = "secret-row";
      const pinPill = document.createElement("span");
      pinPill.className = "pin-badge";
      pinPill.textContent = "PINNED";
      metaRow.appendChild(pinPill);
      body.appendChild(metaRow);
    }

    li.appendChild(body);

    const actions = document.createElement("div");
    actions.className = "clip-actions";

    const ageEl = document.createElement("span");
    ageEl.className = "clip-age";
    ageEl.dataset.createdAt = String(item.created_at);
    ageEl.textContent = formatRelativeTime(item.created_at, nowSec);
    actions.appendChild(ageEl);

    const pinBtn = document.createElement("button");
    pinBtn.type = "button";
    pinBtn.tabIndex = -1;
    pinBtn.className = item.is_pinned ? "row-btn row-btn-pin is-active" : "row-btn";
    pinBtn.textContent = item.is_pinned ? "Unpin" : "Pin";
    pinBtn.setAttribute("aria-label", item.is_pinned ? "Unpin entry" : "Pin entry");
    pinBtn.addEventListener("click", (event) => {
      event.stopPropagation();
      callbacks.onTogglePin(item.id);
    });
    actions.appendChild(pinBtn);

    if (item.is_sensitive) {
      const revealBtn = document.createElement("button");
      revealBtn.type = "button";
      revealBtn.tabIndex = -1;
      revealBtn.className = "row-btn";
      revealBtn.textContent = isRevealed ? "Mask" : "Reveal";
      revealBtn.setAttribute(
        "aria-label",
        isRevealed ? "Mask sensitive value" : "Reveal sensitive value"
      );
      revealBtn.addEventListener("click", (event) => {
        event.stopPropagation();
        callbacks.onToggleReveal(item.id);
      });
      actions.appendChild(revealBtn);
    }

    if (item.content_type === "image") {
      const ocrBtn = document.createElement("button");
      ocrBtn.type = "button";
      ocrBtn.tabIndex = -1;
      ocrBtn.className = "row-btn row-btn-accent";
      ocrBtn.disabled = !callbacks.ocrAvailable || !callbacks.ocrEnabled || isOcrBusy;
      ocrBtn.textContent = isOcrBusy ? "OCR…" : "OCR";
      ocrBtn.setAttribute(
        "aria-label",
        !callbacks.ocrEnabled
          ? "Local OCR disabled in Settings"
          : callbacks.ocrAvailable
            ? "Extract text with OCR"
            : "Tesseract OCR unavailable"
      );
      ocrBtn.addEventListener("click", (event) => {
        event.stopPropagation();
        callbacks.onRunOcr(item.id);
      });
      actions.appendChild(ocrBtn);
    }

    const delBtn = document.createElement("button");
    delBtn.type = "button";
    delBtn.tabIndex = -1;
    delBtn.className = "row-btn row-btn-danger";
    delBtn.textContent = "×";
    delBtn.setAttribute("aria-label", "Delete entry");
    delBtn.addEventListener("click", (event) => {
      event.stopPropagation();
      callbacks.onDelete(item.id);
    });
    actions.appendChild(delBtn);

    li.appendChild(actions);
    fragment.appendChild(li);
  });

  listEl.replaceChildren(fragment);
}
