'use strict';

const COLS = 6;
const ROW_HEIGHT = 172; // 164px tile + 8px gap
const OVERSCAN_ROWS = 2;
const PAGE_SIZE = 120; // 20 rows per SQLite page
const MAX_CACHED_PAGES = 6;

const viewport = document.getElementById('viewport');
const spacer = document.getElementById('spacer');
const grid = document.getElementById('grid');
const statusEl = document.getElementById('status');
const liveOverlay = document.getElementById('liveOverlay');
const liveVideo = document.getElementById('liveVideo');
const closeLive = document.getElementById('closeLive');

let totalCount = 0;
let totalRows = 0;
let tilePool = [];
const pageCache = new Map();
const pendingPages = new Set();
let lastStartRow = -1;
let renderScheduled = false;

function toFileUrl(p) {
  if (!p) return '';
  const norm = p.replaceAll('\\', '/');
  if (norm.startsWith('/')) return encodeURI(`file://${norm}`);
  return encodeURI(`file:///${norm}`);
}

function formatDate(epochSec) {
  if (!epochSec) return '';
  const d = new Date(epochSec * 1000);
  return d.toISOString().slice(0, 10);
}

function createTileNode() {
  const el = document.createElement('div');
  el.className = 'tile';
  const img = document.createElement('img');
  img.decoding = 'async';
  img.loading = 'eager';
  const badge = document.createElement('span');
  badge.className = 'badge';
  const caption = document.createElement('div');
  caption.className = 'caption';
  el.appendChild(img);
  el.appendChild(badge);
  el.appendChild(caption);

  el.addEventListener('click', async () => {
    const item = el._item;
    if (!item || !item.videoPath) return;
    try {
      const res = await window.galleryApi.prepareLivePhoto(item.stillPath || '', item.videoPath);
      liveVideo.src = res.videoUrl;
      liveOverlay.classList.add('open');
      liveVideo.play().catch(() => {});
    } catch {
      // Ignore synthetic paths that do not exist on disk in seeded-10k.db
    }
  });

  return { el, img, badge, caption };
}

closeLive.addEventListener('click', () => {
  liveVideo.pause();
  liveVideo.removeAttribute('src');
  liveOverlay.classList.remove('open');
});

function ensurePoolSize(count) {
  while (tilePool.length < count) {
    const tile = createTileNode();
    grid.appendChild(tile.el);
    tilePool.push(tile);
  }
}

function evictOldPages(keepMinPage, keepMaxPage) {
  if (pageCache.size <= MAX_CACHED_PAGES) return;
  for (const key of pageCache.keys()) {
    if (key < keepMinPage - 1 || key > keepMaxPage + 1) {
      pageCache.delete(key);
      if (pageCache.size <= MAX_CACHED_PAGES) break;
    }
  }
}

async function fetchPage(pageIdx) {
  if (pageCache.has(pageIdx) || pendingPages.has(pageIdx)) return;
  const offset = pageIdx * PAGE_SIZE;
  if (offset >= totalCount) return;
  pendingPages.add(pageIdx);
  try {
    const rows = await window.galleryApi.getPage(offset, PAGE_SIZE);
    pageCache.set(pageIdx, rows);
  } finally {
    pendingPages.delete(pageIdx);
    scheduleRender(true);
  }
}

function getItem(index) {
  const pageIdx = Math.floor(index / PAGE_SIZE);
  const page = pageCache.get(pageIdx);
  if (!page) return null;
  return page[index % PAGE_SIZE] || null;
}

function renderViewport(force = false) {
  renderScheduled = false;
  const vh = viewport.clientHeight || 716;
  const scrollTop = viewport.scrollTop;
  const visibleRows = Math.ceil(vh / ROW_HEIGHT) + OVERSCAN_ROWS * 2;
  const startRow = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN_ROWS);
  const endRow = Math.min(totalRows, startRow + visibleRows);

  if (!force && startRow === lastStartRow) return;
  lastStartRow = startRow;

  const firstIdx = startRow * COLS;
  const lastIdx = Math.min(totalCount - 1, endRow * COLS - 1);
  const minPage = Math.floor(firstIdx / PAGE_SIZE);
  const maxPage = Math.floor(Math.max(0, lastIdx) / PAGE_SIZE);

  for (let p = minPage; p <= maxPage; p++) {
    if (!pageCache.has(p)) {
      fetchPage(p);
    }
  }
  evictOldPages(minPage, maxPage);

  const slotCount = Math.max(0, (endRow - startRow) * COLS);
  ensurePoolSize(slotCount);
  grid.style.transform = `translate3d(0, ${startRow * ROW_HEIGHT}px, 0)`;

  for (let i = 0; i < tilePool.length; i++) {
    const tile = tilePool[i];
    const itemIdx = firstIdx + i;
    if (i >= slotCount || itemIdx >= totalCount) {
      tile.el.style.display = 'none';
      tile.el._item = null;
      continue;
    }
    tile.el.style.display = '';
    const item = getItem(itemIdx);
    tile.el._item = item;
    if (!item) {
      if (tile.img.dataset.src !== '') {
        tile.img.removeAttribute('src');
        tile.img.dataset.src = '';
      }
      tile.badge.textContent = '';
      tile.caption.textContent = `#${itemIdx + 1}`;
      continue;
    }

    const src = toFileUrl(item.thumbPath || item.stillPath || '');
    if (tile.img.dataset.src !== src) {
      tile.img.dataset.src = src;
      tile.img.src = src;
    }
    if (item.mediaType === 'live_photo') {
      tile.badge.textContent = 'LIVE';
      tile.badge.className = 'badge live';
      tile.badge.style.display = '';
    } else if (item.mediaType === 'video') {
      tile.badge.textContent = 'VIDEO';
      tile.badge.className = 'badge';
      tile.badge.style.display = '';
    } else {
      tile.badge.style.display = 'none';
    }
    tile.caption.textContent = `${formatDate(item.capturedAt)} · #${item.id}`;
  }

  statusEl.textContent = `${totalCount.toLocaleString()} items · rows ${startRow + 1}-${endRow} / ${totalRows} · DOM pool ${tilePool.length}`;
}

function scheduleRender(force = false) {
  if (renderScheduled && !force) return;
  renderScheduled = true;
  requestAnimationFrame(() => renderViewport(force));
}

viewport.addEventListener('scroll', () => scheduleRender(false), { passive: true });
window.addEventListener('resize', () => scheduleRender(true));

async function runBenchScroll() {
  // Wait 2 animation frames so initial viewport tiles are painted
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  await window.galleryApi.benchEvent('UI_READY');

  // Contract: remain idle for 4 seconds
  await new Promise((r) => setTimeout(r, 4000));

  // Contract: perform 5 seconds of continuous virtualized scrolling across the 10,000 rows
  const maxScroll = Math.max(0, spacer.offsetHeight - viewport.clientHeight);
  const durationMs = 5000;
  const startTime = performance.now();

  await new Promise((resolve) => {
    function step(now) {
      const elapsed = now - startTime;
      const t = Math.min(1, elapsed / durationMs);
      viewport.scrollTop = Math.floor(t * maxScroll);
      renderViewport(false);
      if (t < 1) {
        requestAnimationFrame(step);
      } else {
        resolve();
      }
    }
    requestAnimationFrame(step);
  });

  await window.galleryApi.benchEvent('UI_SCROLL_DONE');
}

async function init() {
  const cfg = await window.galleryApi.getConfig();
  totalCount = await window.galleryApi.getCount();
  totalRows = Math.ceil(totalCount / COLS);
  spacer.style.height = `${totalRows * ROW_HEIGHT + 16}px`;

  // Preload initial pages before rendering initial viewport
  await Promise.all([fetchPage(0), fetchPage(1)]);
  renderViewport(true);

  if (cfg.benchScroll) {
    runBenchScroll();
  }
}

init().catch((err) => {
  statusEl.textContent = `Error: ${err.message}`;
});
