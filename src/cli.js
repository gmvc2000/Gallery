'use strict';

const path = require('node:path');
const native = require(path.join(__dirname, '..', 'native', 'gallery_native.node'));
const codec = require('./codec');

function parseFlags(argv) {
  const flags = {};
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg.startsWith('--')) {
      const key = arg.slice(2);
      const next = argv[i + 1];
      if (next !== undefined && !next.startsWith('--')) {
        flags[key] = next;
        i++;
      } else {
        flags[key] = true;
      }
    }
  }
  return flags;
}

function requireFlag(flags, name) {
  const val = flags[name];
  if (!val || val === true) {
    throw new Error(`Missing required flag --${name}`);
  }
  return String(val);
}

async function main() {
  const subcmd = process.argv[2];
  const flags = parseFlags(process.argv.slice(3));

  switch (subcmd) {
    case 'index': {
      const corpus = requireFlag(flags, 'corpus');
      const db = requireFlag(flags, 'db');
      const summary = native.indexCorpus(corpus, db);
      console.log(JSON.stringify(summary));
      break;
    }
    case 'thumbnails': {
      const corpus = requireFlag(flags, 'corpus');
      const manifest = requireFlag(flags, 'manifest');
      const out = requireFlag(flags, 'out');
      const count = await codec.generateThumbnails(corpus, manifest, out);
      console.log(JSON.stringify({ generated: count }));
      break;
    }
    case 'playback-bench': {
      const still = requireFlag(flags, 'still');
      const video = requireFlag(flags, 'video');
      const cache = requireFlag(flags, 'cache');
      const trials = Number.parseInt(flags.trials || '5', 10);
      const result = await codec.runPlaybackBench(still, video, cache, trials);
      console.log(JSON.stringify(result));
      break;
    }
    case 'dedup': {
      const corpus = requireFlag(flags, 'corpus');
      const db = requireFlag(flags, 'db');
      const out = requireFlag(flags, 'out');
      const summary = native.dedupCorpus(corpus, db, out);
      console.log(JSON.stringify(summary));
      break;
    }
    case 'watch': {
      const dir = requireFlag(flags, 'dir');
      const db = requireFlag(flags, 'db');
      const readyFile = requireFlag(flags, 'ready-file');
      native.watchDirectory(dir, db, readyFile);
      break;
    }
    case 'trash-test': {
      const filesRaw = requireFlag(flags, 'files');
      const files = filesRaw
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean);
      const count = native.trashFiles(files);
      console.log(JSON.stringify({ trashed: count }));
      break;
    }
    case 'sibling-test': {
      const original = requireFlag(flags, 'original');
      const db = requireFlag(flags, 'db');
      const res = native.createSiblingEdit(original, db);
      console.log(JSON.stringify(res));
      break;
    }
    default:
      throw new Error(
        `Unknown subcommand "${subcmd}". Expected one of: index, thumbnails, playback-bench, dedup, watch, trash-test, sibling-test`
      );
  }
}

main().catch((err) => {
  console.error(err && err.stack ? err.stack : String(err));
  process.exit(1);
});
