'use strict';

const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { app, BrowserWindow, ipcMain, shell } = require('electron');

const native = require(path.join(__dirname, '..', 'native', 'gallery_native.node'));
const codec = require('./codec');

function parseArgs(argv) {
  let dbPath = null;
  let benchScroll = false;
  for (let i = 1; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--db' && i + 1 < argv.length) {
      dbPath = argv[++i];
    } else if (a === '--bench-scroll') {
      benchScroll = true;
    }
  }
  return { dbPath, benchScroll };
}

function writeStdoutLine(line) {
  const payload = `${line}\n`;
  try {
    fs.writeSync(1, payload);
  } catch {
    process.stdout.write(payload);
  }
}

const { dbPath, benchScroll } = parseArgs(process.argv);
const liveMediaFiles = new Map();
let rangeServer = null;
let mainWindow = null;

async function ensureRangeServer() {
  if (!rangeServer) {
    rangeServer = await codec.startRangeMediaServer(liveMediaFiles);
  }
  return rangeServer;
}

function createWindow() {
  mainWindow = new BrowserWindow({
    width: 1120,
    height: 760,
    backgroundColor: '#101114',
    title: 'Gallery PoC — Electron + Rust napi-rs',
    show: true,
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: false,
      spellcheck: false,
    },
  });

  mainWindow.setMenuBarVisibility(false);
  mainWindow.loadFile(path.join(__dirname, 'renderer.html'));
  mainWindow.on('closed', () => {
    mainWindow = null;
  });
}

app.whenReady().then(() => {
  ipcMain.handle('gallery:getConfig', () => ({
    dbPath,
    benchScroll,
  }));

  ipcMain.handle('gallery:getCount', () => {
    if (!dbPath) return 0;
    return native.getTimelineCount(dbPath);
  });

  ipcMain.handle('gallery:getPage', (_evt, offset, limit) => {
    if (!dbPath) return [];
    return native.queryTimelinePage(dbPath, offset, limit);
  });

  ipcMain.handle('gallery:trashItem', async (_evt, filePath) => {
    await shell.trashItem(filePath);
    return { ok: true };
  });

  ipcMain.handle('gallery:createSiblingEdit', (_evt, origPath) => {
    if (!dbPath) throw new Error('No database open');
    return native.createSiblingEdit(origPath, dbPath);
  });

  ipcMain.handle('gallery:prepareLivePhoto', async (_evt, stillPath, videoPath) => {
    const cacheDir = path.join(os.tmpdir(), 'gallery-electron-live-cache');
    const { cachedWebm, cachedStill } = codec.ensureLivePhotoCache(stillPath, videoPath, cacheDir);
    const srv = await ensureRangeServer();
    const vidKey = `${path.basename(cachedWebm)}`;
    const stillKey = `${path.basename(cachedStill)}`;
    liveMediaFiles.set(vidKey, cachedWebm);
    if (fs.existsSync(cachedStill)) {
      liveMediaFiles.set(stillKey, cachedStill);
    }
    return {
      videoUrl: srv.urlFor(vidKey),
      stillUrl: fs.existsSync(cachedStill) ? srv.urlFor(stillKey) : null,
    };
  });

  ipcMain.handle('gallery:benchEvent', (_evt, eventName) => {
    if (eventName === 'UI_READY') {
      writeStdoutLine('UI_READY');
    } else if (eventName === 'UI_SCROLL_DONE') {
      writeStdoutLine('UI_SCROLL_DONE');
      setTimeout(() => {
        app.quit();
      }, 40);
    }
    return true;
  });

  createWindow();
});

app.on('window-all-closed', () => {
  if (rangeServer) {
    rangeServer.server.close();
    rangeServer = null;
  }
  app.quit();
});
