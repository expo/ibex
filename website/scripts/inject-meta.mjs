#!/usr/bin/env bun
// Post-build step for `website/dist/`:
// Exact3's static web emitter currently writes `<title>` and `<meta name="description">`
// but does not yet emit OpenGraph / Twitter Card tags or a favicon from `head`.
// This script copies `assets/og-image.png` and `assets/ibex-small.svg` into `dist/`
// and injects canonical/OG/Twitter/favicon tags into `dist/index.html` and `dist/404.html`.
import { copyFileSync, existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const ROOT = resolve(import.meta.dir, '..');
const DIST = join(ROOT, 'dist');
const SITE_URL = 'https://ibex.expo.dev';
const TITLE = 'Ibex — The fastest JIT-less TypeScript VM, made for pairing with Rust';
const DESCRIPTION =
  'Ibex is an embeddable, AOT-compilable, capability-safe TypeScript and JavaScript VM written in Rust — #1 JIT-less VM on v8-v7 with zero-copy Rust ↔ TS data sharing.';
const OG_IMAGE_URL = `${SITE_URL}/og-image.png`;

if (!existsSync(join(DIST, 'index.html'))) {
  throw new Error(`Missing ${join(DIST, 'index.html')}; run exact --static-web build first`);
}

copyFileSync(join(ROOT, 'assets', 'og-image.png'), join(DIST, 'og-image.png'));
copyFileSync(join(ROOT, 'assets', 'ibex-small.svg'), join(DIST, 'favicon.svg'));

const socialTags = [
  `<link rel="canonical" href="${SITE_URL}/">`,
  `<link rel="icon" type="image/svg+xml" href="/favicon.svg">`,
  `<meta property="og:type" content="website">`,
  `<meta property="og:site_name" content="Ibex">`,
  `<meta property="og:url" content="${SITE_URL}/">`,
  `<meta property="og:title" content="${TITLE}">`,
  `<meta property="og:description" content="${DESCRIPTION}">`,
  `<meta property="og:image" content="${OG_IMAGE_URL}">`,
  `<meta property="og:image:type" content="image/png">`,
  `<meta property="og:image:width" content="1200">`,
  `<meta property="og:image:height" content="630">`,
  `<meta property="og:image:alt" content="Ibex mascot and wordmark — The fastest JIT-less TypeScript VM, made for pairing with Rust">`,
  `<meta name="twitter:card" content="summary_large_image">`,
  `<meta name="twitter:title" content="${TITLE}">`,
  `<meta name="twitter:description" content="${DESCRIPTION}">`,
  `<meta name="twitter:image" content="${OG_IMAGE_URL}">`,
  `<meta name="twitter:image:alt" content="Ibex mascot and wordmark — The fastest JIT-less TypeScript VM, made for pairing with Rust">`,
].join('');

for (const file of ['index.html', '404.html']) {
  const path = join(DIST, file);
  if (!existsSync(path)) continue;
  let html = readFileSync(path, 'utf8');
  html = html.replace('<link rel="icon" href="data:,">', '');
  if (!html.includes('</head>')) {
    throw new Error(`${file} is missing </head>`);
  }
  html = html.replace('</head>', `${socialTags}</head>`);
  writeFileSync(path, html);
}

console.log('Injected OpenGraph, Twitter Card, canonical, and favicon tags into dist/{index,404}.html');
