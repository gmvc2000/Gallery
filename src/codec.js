'use strict';

const fs = require('node:fs');
const path = require('node:path');
const http = require('node:http');
const crypto = require('node:crypto');
const { execFile, execFileSync } = require('node:child_process');
const { performance } = require('node:perf_hooks');

function execFileAsync(cmd, args) {
  return new Promise((resolve, reject) => {
    execFile(cmd, args, { windowsHide: true, maxBuffer: 8 * 1024 * 1024 }, (err, stdout, stderr) => {
      if (err) {
        err.stderr = stderr;
        err.stdout = stdout;
        reject(err);
      } else {
        resolve({ stdout, stderr });
      }
    });
  });
}

async function generateThumbnails(corpusDir, manifestPath, outDir) {
  const raw = fs.readFileSync(manifestPath, 'utf8').replace(/^\uFEFF/, '');
  const manifest = JSON.parse(raw);
  fs.mkdirSync(outDir, { recursive: true });

  const concurrency = 4;
  let idx = 0;

  async function worker() {
    while (idx < manifest.length) {
      const item = manifest[idx++];
      const inputPath = path.join(corpusDir, item.rel);
      const outputPath = path.join(outDir, `${item.kind}.webp`);

      // Pure-LGPL FFmpeg decode (handles JPG, PNG, HEIC, H.264 MOV, HEVC MOV with zero Store extensions)
      await execFileAsync('ffmpeg', [
        '-y',
        '-hide_banner',
        '-loglevel',
        'error',
        '-i',
        inputPath,
        '-frames:v',
        '1',
        '-vf',
        'scale=320:-2:force_original_aspect_ratio=decrease',
        '-c:v',
        'libwebp',
        '-quality',
        '80',
        outputPath,
      ]);
    }
  }

  const workers = [];
  for (let i = 0; i < Math.min(concurrency, manifest.length); i++) {
    workers.push(worker());
  }
  await Promise.all(workers);
  return manifest.length;
}

function getCacheKey(videoPath) {
  const st = fs.statSync(videoPath);
  const hash = crypto
    .createHash('sha256')
    .update(`${path.resolve(videoPath)}|${st.size}|${st.mtimeMs}`)
    .digest('hex')
    .slice(0, 16);
  return hash;
}

/**
 * Transcode an iOS HEVC .MOV Live Photo into a cached, royalty-free WebM (VP8 + Opus)
 * playable natively inside Chromium/Electron without proprietary Store codecs.
 */
function ensureLivePhotoCache(stillPath, videoPath, cacheDir) {
  fs.mkdirSync(cacheDir, { recursive: true });
  const key = getCacheKey(videoPath);
  const cachedWebm = path.join(cacheDir, `${key}.webm`);
  const cachedStill = path.join(cacheDir, `${key}_still.webp`);

  if (!fs.existsSync(cachedWebm)) {
    const tmpWebm = `${cachedWebm}.tmp.webm`;
    execFileSync(
      'ffmpeg',
      [
        '-y',
        '-hide_banner',
        '-loglevel',
        'error',
        '-i',
        videoPath,
        '-c:v',
        'libvpx',
        '-deadline',
        'realtime',
        '-cpu-used',
        '8',
        '-b:v',
        '1200k',
        '-c:a',
        'libopus',
        '-b:a',
        '96k',
        tmpWebm,
      ],
      { windowsHide: true }
    );
    fs.renameSync(tmpWebm, cachedWebm);
  }

  if (stillPath && fs.existsSync(stillPath) && !fs.existsSync(cachedStill)) {
    const tmpStill = `${cachedStill}.tmp.webp`;
    execFileSync(
      'ffmpeg',
      [
        '-y',
        '-hide_banner',
        '-loglevel',
        'error',
        '-i',
        stillPath,
        '-frames:v',
        '1',
        '-c:v',
        'libwebp',
        '-quality',
        '85',
        tmpStill,
      ],
      { windowsHide: true }
    );
    fs.renameSync(tmpStill, cachedStill);
  }

  return { cachedWebm, cachedStill };
}

function startRangeMediaServer(fileMap) {
  const token = crypto.randomBytes(12).toString('hex');
  const server = http.createServer((req, res) => {
    const urlObj = new URL(req.url, 'http://127.0.0.1');
    if (urlObj.searchParams.get('token') !== token) {
      res.writeHead(403);
      res.end('Forbidden');
      return;
    }
    const key = urlObj.pathname.replace(/^\/+/, '');
    const filePath = fileMap.get(key);
    if (!filePath || !fs.existsSync(filePath)) {
      res.writeHead(404);
      res.end('Not found');
      return;
    }
    const stat = fs.statSync(filePath);
    const total = stat.size;
    const contentType = filePath.endsWith('.webm')
      ? 'video/webm'
      : filePath.endsWith('.webp')
        ? 'image/webp'
        : 'application/octet-stream';

    const range = req.headers.range;
    if (range) {
      const m = /^bytes=(\d*)-(\d*)$/.exec(range);
      if (!m) {
        res.writeHead(416, { 'Content-Range': `bytes */${total}` });
        res.end();
        return;
      }
      const start = m[1] ? Number.parseInt(m[1], 10) : 0;
      const end = m[2] ? Math.min(Number.parseInt(m[2], 10), total - 1) : total - 1;
      if (start > end || start >= total) {
        res.writeHead(416, { 'Content-Range': `bytes */${total}` });
        res.end();
        return;
      }
      res.writeHead(206, {
        'Content-Type': contentType,
        'Content-Range': `bytes ${start}-${end}/${total}`,
        'Accept-Ranges': 'bytes',
        'Content-Length': end - start + 1,
      });
      fs.createReadStream(filePath, { start, end }).pipe(res);
    } else {
      res.writeHead(200, {
        'Content-Type': contentType,
        'Accept-Ranges': 'bytes',
        'Content-Length': total,
      });
      fs.createReadStream(filePath).pipe(res);
    }
  });

  return new Promise((resolve, reject) => {
    server.on('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address();
      resolve({
        server,
        port: addr.port,
        token,
        urlFor: (key) => `http://127.0.0.1:${addr.port}/${key}?token=${token}`,
      });
    });
  });
}

function fetchRange206(url, endByte) {
  return new Promise((resolve, reject) => {
    const req = http.get(
      url,
      { headers: { Range: `bytes=0-${endByte}` } },
      (res) => {
        const chunks = [];
        res.on('data', (c) => chunks.push(c));
        res.on('end', () => {
          resolve({
            statusCode: res.statusCode,
            contentRange: res.headers['content-range'] || '',
            bytes: Buffer.concat(chunks),
          });
        });
      }
    );
    req.on('error', reject);
  });
}

async function verifyPlaybackTrial(mediaUrl, cachedWebmPath) {
  const t0 = performance.now();
  // 1. Perform real loopback HTTP 206 byte-range fetch (same path Electron <video> uses)
  const fileSize = fs.statSync(cachedWebmPath).size;
  const rangeRes = await fetchRange206(mediaUrl, Math.min(65535, fileSize - 1));
  if (rangeRes.statusCode !== 206 || rangeRes.bytes.length === 0) {
    throw new Error(`Expected HTTP 206 from loopback range server, got ${rangeRes.statusCode}`);
  }

  // 2. Decode first video frame + verify audio stream packets via pure-LGPL ffmpeg over loopback URL
  const { stdout } = await execFileAsync('ffprobe', [
    '-hide_banner',
    '-v',
    'error',
    '-show_entries',
    'stream=codec_type,codec_name,width,height,channels,sample_rate',
    '-of',
    'json',
    mediaUrl,
  ]);
  const info = JSON.parse(stdout);
  const streams = info.streams || [];
  const hasVideo = streams.some((s) => s.codec_type === 'video' && Number(s.width) > 0 && Number(s.height) > 0);
  const hasAudio = streams.some((s) => s.codec_type === 'audio' && Number(s.channels) > 0);

  // Decode 1 video frame + 1 audio frame from the loopback HTTP 206 stream to confirm playable decode
  await execFileAsync('ffmpeg', [
    '-hide_banner',
    '-loglevel',
    'error',
    '-i',
    mediaUrl,
    '-frames:v',
    '1',
    '-frames:a',
    '1',
    '-f',
    'null',
    '-',
  ]);

  const elapsedMs = Number((performance.now() - t0).toFixed(2));
  return { elapsedMs, hasVideo, hasAudio };
}

async function runPlaybackBench(stillPath, videoPath, cacheDir, trials) {
  // Warm-up transcode & cache (HEVC .MOV -> LGPL WebM VP8+Opus; HEIC -> WebP still)
  const { cachedWebm, cachedStill } = ensureLivePhotoCache(stillPath, videoPath, cacheDir);

  const fileMap = new Map([
    ['live.webm', cachedWebm],
    ['still.webp', cachedStill],
  ]);
  const srv = await startRangeMediaServer(fileMap);
  const mediaUrl = srv.urlFor('live.webm');

  try {
    // 1 warm-up trial
    await verifyPlaybackTrial(mediaUrl, cachedWebm);

    // N timed warm trials
    const trialsMs = [];
    let audioVerified = true;
    let firstFrameVerified = true;

    for (let i = 0; i < trials; i++) {
      const r = await verifyPlaybackTrial(mediaUrl, cachedWebm);
      trialsMs.push(r.elapsedMs);
      audioVerified = audioVerified && r.hasAudio;
      firstFrameVerified = firstFrameVerified && r.hasVideo;
    }

    return {
      trials_ms: trialsMs,
      audio_verified: audioVerified,
      first_frame_verified: firstFrameVerified,
    };
  } finally {
    await new Promise((resolve) => srv.server.close(resolve));
  }
}

module.exports = {
  generateThumbnails,
  ensureLivePhotoCache,
  startRangeMediaServer,
  runPlaybackBench,
};
