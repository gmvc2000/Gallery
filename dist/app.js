(() => {
  const invoke = window.__TAURI__.core.invoke;

  const COLS = 5;
  const ROW_HEIGHT = 178; // 168px tile + 10px gap
  const OVERSCAN_ROWS = 2;
  const PAGE_SIZE = 100; // SQLite slice size (20 rows)
  const MAX_CACHED_PAGES = 12; // Bounded LRU cache keeps JS heap tiny

  const viewport = document.getElementById("viewport");
  const spacer = document.getElementById("spacer");
  const gridLayer = document.getElementById("grid-layer");
  const statsEl = document.getElementById("stats");

  let config = null;
  let totalRows = 0;
  let totalHeight = 0;
  let pool = [];
  const pageCache = new Map(); // pageIndex -> TimelineItem[]
  const inflight = new Map(); // pageIndex -> Promise

  function buildRowPool(poolSize) {
    gridLayer.innerHTML = "";
    pool = [];
    for (let r = 0; r < poolSize; r++) {
      const rowEl = document.createElement("div");
      rowEl.className = "grid-row";
      const tiles = [];
      for (let c = 0; c < COLS; c++) {
        const tile = document.createElement("div");
        tile.className = "tile hidden";

        const img = document.createElement("img");
        img.decoding = "async";
        img.loading = "eager";
        img.alt = "";

        const badge = document.createElement("span");
        badge.className = "badge";
        badge.style.display = "none";

        const meta = document.createElement("div");
        meta.className = "tile-meta";
        const nameSpan = document.createElement("span");
        nameSpan.className = "tile-name";
        const dateSpan = document.createElement("span");
        meta.appendChild(nameSpan);
        meta.appendChild(dateSpan);

        tile.appendChild(img);
        tile.appendChild(badge);
        tile.appendChild(meta);
        rowEl.appendChild(tile);
        tiles.push({ tile, img, badge, nameSpan, dateSpan, lastSrc: "" });
      }
      gridLayer.appendChild(rowEl);
      pool.push({ rowEl, tiles, assignedRow: -1 });
    }
  }

  function evictCacheIfNeeded() {
    while (pageCache.size > MAX_CACHED_PAGES) {
      const oldestKey = pageCache.keys().next().value;
      pageCache.delete(oldestKey);
    }
  }

  function fetchPage(pageIdx) {
    if (pageCache.has(pageIdx)) {
      const val = pageCache.get(pageIdx);
      pageCache.delete(pageIdx);
      pageCache.set(pageIdx, val);
      return Promise.resolve(val);
    }
    if (inflight.has(pageIdx)) {
      return inflight.get(pageIdx);
    }
    const offset = pageIdx * PAGE_SIZE;
    const p = invoke("get_timeline_slice", { offset, limit: PAGE_SIZE })
      .then((rows) => {
        pageCache.set(pageIdx, rows);
        evictCacheIfNeeded();
        inflight.delete(pageIdx);
        return rows;
      })
      .catch((err) => {
        inflight.delete(pageIdx);
        console.error("slice fetch error:", err);
        return [];
      });
    inflight.set(pageIdx, p);
    return p;
  }

  function getCachedItem(index) {
    const pageIdx = Math.floor(index / PAGE_SIZE);
    const page = pageCache.get(pageIdx);
    if (!page) return null;
    return page[index - pageIdx * PAGE_SIZE] || null;
  }

  function basename(p) {
    const idx = Math.max(p.lastIndexOf("/"), p.lastIndexOf("\\"));
    return idx >= 0 ? p.slice(idx + 1) : p;
  }

  function formatDate(epochSec) {
    const d = new Date(epochSec * 1000);
    const y = d.getUTCFullYear();
    const m = String(d.getUTCMonth() + 1).padStart(2, "0");
    const day = String(d.getUTCDate()).padStart(2, "0");
    return `${y}-${m}-${day}`;
  }

  function renderViewport() {
    if (!config) return;
    const scrollTop = viewport.scrollTop;
    const vh = viewport.clientHeight || 672;
    const startRow = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN_ROWS);
    const visibleRows = Math.ceil(vh / ROW_HEIGHT) + OVERSCAN_ROWS * 2;
    const endRow = Math.min(totalRows - 1, startRow + visibleRows - 1);

    // Ensure needed SQLite pages are fetched
    const startItem = startRow * COLS;
    const endItem = Math.min(config.total_count - 1, (endRow + 1) * COLS - 1);
    const firstPage = Math.floor(startItem / PAGE_SIZE);
    const lastPage = Math.floor(Math.max(0, endItem) / PAGE_SIZE);
    let needRefetchRender = false;
    for (let pg = firstPage; pg <= lastPage; pg++) {
      if (!pageCache.has(pg)) {
        needRefetchRender = true;
        fetchPage(pg).then(() => renderViewport());
      }
    }

    for (let slot = 0; slot < pool.length; slot++) {
      const entry = pool[slot];
      const rowIdx = startRow + slot;
      if (rowIdx > endRow) {
        entry.rowEl.style.display = "none";
        continue;
      }
      entry.rowEl.style.display = "grid";
      entry.rowEl.style.transform = `translate3d(0, ${rowIdx * ROW_HEIGHT}px, 0)`;

      for (let c = 0; c < COLS; c++) {
        const itemIdx = rowIdx * COLS + c;
        const cell = entry.tiles[c];
        if (itemIdx >= config.total_count) {
          cell.tile.classList.add("hidden");
          continue;
        }
        cell.tile.classList.remove("hidden");
        const item = getCachedItem(itemIdx);
        if (!item) {
          cell.nameSpan.textContent = `#${itemIdx + 1}`;
          cell.dateSpan.textContent = "";
          cell.badge.style.display = "none";
          continue;
        }
        cell.nameSpan.textContent = basename(item.file_path);
        cell.dateSpan.textContent = formatDate(item.captured_at);

        if (item.media_type === "live_photo") {
          cell.badge.textContent = "LIVE";
          cell.badge.className = "badge live";
          cell.badge.style.display = "inline-block";
        } else if (item.media_type === "video") {
          cell.badge.textContent = "VIDEO";
          cell.badge.className = "badge video";
          cell.badge.style.display = "inline-block";
        } else {
          cell.badge.style.display = "none";
        }

        if (item.thumb_path) {
          const url = `${config.media_base_url}/thumb?p=${encodeURIComponent(item.thumb_path)}`;
          if (cell.lastSrc !== url) {
            cell.lastSrc = url;
            cell.img.src = url;
          }
        }
      }
    }

    const shownStart = Math.min(config.total_count, startRow * COLS + 1);
    const shownEnd = Math.min(config.total_count, (endRow + 1) * COLS);
    statsEl.textContent = `${config.total_count.toLocaleString()} items · viewing ${shownStart.toLocaleString()}–${shownEnd.toLocaleString()}${needRefetchRender ? " · loading" : ""}`;
  }

  let rafPending = false;
  viewport.addEventListener(
    "scroll",
    () => {
      if (!rafPending) {
        rafPending = true;
        requestAnimationFrame(() => {
          rafPending = false;
          renderViewport();
        });
      }
    },
    { passive: true }
  );

  function sleep(ms) {
    return new Promise((resolve) => setTimeout(resolve, ms));
  }

  async function runBenchScroll() {
    // 4 seconds idle window (matches CONTRACT.md)
    await sleep(4000);

    // 5 seconds continuous smooth virtualized scrolling across all 10,000 rows
    const maxScroll = Math.max(0, totalHeight - viewport.clientHeight);
    const durationMs = 5000;
    const startTs = performance.now();

    await new Promise((resolve) => {
      function step(now) {
        const elapsed = now - startTs;
        const progress = Math.min(1, elapsed / durationMs);
        viewport.scrollTop = Math.floor(progress * maxScroll);
        renderViewport();
        if (progress < 1) {
          requestAnimationFrame(step);
        } else {
          resolve();
        }
      }
      requestAnimationFrame(step);
    });

    await invoke("notify_scroll_done");
  }

  async function init() {
    config = await invoke("get_app_config");
    totalRows = Math.ceil(config.total_count / COLS);
    totalHeight = totalRows * ROW_HEIGHT + 24;
    spacer.style.height = `${totalHeight}px`;

    const poolSize = Math.ceil((viewport.clientHeight || 672) / ROW_HEIGHT) + OVERSCAN_ROWS * 2 + 2;
    buildRowPool(poolSize);

    // Load initial viewport page synchronously before emitting UI_READY
    await fetchPage(0);
    renderViewport();

    // Wait two animation frames so initial tiles are committed to the compositor
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    await invoke("notify_ui_ready");

    if (config.bench_scroll) {
      await runBenchScroll();
    }
  }

  window.addEventListener("DOMContentLoaded", () => {
    init().catch((err) => {
      console.error("Gallery init failed:", err);
      statsEl.textContent = `Init error: ${err}`;
    });
  });
})();
