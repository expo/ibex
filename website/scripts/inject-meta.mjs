#!/usr/bin/env bun
// Post-build step for `website/dist/`:
// Exact3's static web emitter currently writes `<title>` and `<meta name="description">`
// but does not yet emit OpenGraph, Twitter Card, JSON-LD, or top-level crawl files.
// This script copies `assets/og-image.png`, `assets/ibex-small.svg`, and `static/{robots.txt,sitemap.xml,llms.txt}`
// into `dist/` and injects canonical, OG, Twitter, favicon, and JSON-LD tags into `dist/{index,404}.html`.
import { copyFileSync, existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const ROOT = resolve(import.meta.dir, '..');
const DIST = join(ROOT, 'dist');
const SITE_URL = 'https://ibex.expo.dev';
const TITLE = 'Ibex — The fastest JIT-less TypeScript VM, made for pairing with Rust';
const DESCRIPTION =
  'Ibex is an open source, embeddable, JIT-less TypeScript and JavaScript VM written in Rust by Expo — #1 JIT-less VM on v8-v7 with zero-copy Rust ↔ TS data sharing.';
const OG_IMAGE_URL = `${SITE_URL}/og-image.png`;

if (!existsSync(join(DIST, 'index.html'))) {
  throw new Error(`Missing ${join(DIST, 'index.html')}; run exact --static-web build first`);
}

copyFileSync(join(ROOT, 'assets', 'og-image.png'), join(DIST, 'og-image.png'));
copyFileSync(join(ROOT, 'assets', 'ibex-small.svg'), join(DIST, 'favicon.svg'));
for (const file of ['robots.txt', 'sitemap.xml', 'llms.txt']) {
  copyFileSync(join(ROOT, 'static', file), join(DIST, file));
}

const softwareJsonLd = {
  '@context': 'https://schema.org',
  '@type': 'SoftwareSourceCode',
  name: 'Ibex',
  alternateName: 'Ibex by Expo',
  url: `${SITE_URL}/`,
  image: OG_IMAGE_URL,
  description: DESCRIPTION,
  codeRepository: 'https://github.com/expo/ibex',
  sameAs: ['https://github.com/expo/ibex'],
  license: 'https://opensource.org/licenses/MIT',
  softwareVersion: '0.1.1',
  programmingLanguage: ['Rust', 'TypeScript', 'JavaScript', 'C'],
  runtimePlatform: ['iOS', 'Android', 'macOS', 'Linux', 'WebAssembly'],
  author: {
    '@type': 'Organization',
    name: 'Expo',
    url: 'https://expo.dev',
  },
  publisher: {
    '@type': 'Organization',
    name: 'Expo',
    url: 'https://expo.dev',
  },
};

const faqJsonLd = {
  '@context': 'https://schema.org',
  '@type': 'FAQPage',
  mainEntity: [
    {
      '@type': 'Question',
      name: 'What is Ibex?',
      acceptedAnswer: {
        '@type': 'Answer',
        text: 'Ibex is an embeddable, JIT-less TypeScript and JavaScript VM written in Rust with a small C dispatch kernel. It compiles TypeScript directly to compact .ibc bytecode or native AOT code and shares structured data directly with Rust without JSON serialization.',
      },
    },
    {
      '@type': 'Question',
      name: 'Who makes Ibex?',
      acceptedAnswer: {
        '@type': 'Answer',
        text: 'Ibex is an open source project built by Expo (https://expo.dev) to power Exact (https://exact.expo.dev/) across iOS, Android, macOS, and the web, as well as standalone Rust and TypeScript tooling.',
      },
    },
    {
      '@type': 'Question',
      name: 'How does Ibex compare to Hermes, QuickJS, and Bun?',
      acceptedAnswer: {
        '@type': 'Answer',
        text: 'On Apple M5 Ultra running the standard v8-v7 suite, Ibex AOT scores 6,882 and the Ibex interpreter scores 6,552 — ahead of Hermes (5,191), V8 JIT-less (4,587), JSC JIT-less (3,255), and QuickJS (2,963). Bun uses a full multi-tier JIT (93,038 on v8-v7) with a ~96 MiB binary, whereas Ibex stays ~2.7–2.8 MiB stripped without a JIT and transfers 10,000 Rust ↔ TS objects in 197 µs push / 58.3 µs pull (up to 28× faster than V8).',
      },
    },
    {
      '@type': 'Question',
      name: 'Does Ibex work on iOS without a JIT?',
      acceptedAnswer: {
        '@type': 'Answer',
        text: 'Yes. Ibex has no JIT by design, so .ibc bytecode runs on iOS with full App Store compliance and supports dynamic over-the-air updates. Build-time native AOT (--aot and .ibx.ts) can also be linked ahead of time into iOS binaries.',
      },
    },
    {
      '@type': 'Question',
      name: 'How do I embed Ibex in a Rust project?',
      acceptedAnswer: {
        '@type': 'Answer',
        text: 'Add the ibex-vm and ibex-value crates from github.com/expo/ibex to your Cargo.toml, compile your TypeScript to .ibc at build time with ibex3c, and load the bytecode into a Vm with explicit heap and fuel limits. Add ibex-seam when you want zero-copy RowWriter, ArrayView, or serde bridging across the Rust ↔ TS boundary.',
      },
    },
    {
      '@type': 'Question',
      name: 'Is Ibex ready for production at v0.1.1?',
      acceptedAnswer: {
        '@type': 'Answer',
        text: 'Ibex is pre-1.0 (currently standalone-v0.1.1), passes 99.98% of strict ES2024 on tc39/test262, and backs its core security invariants with Verus, Lean 4, CBMC, and Z3 proofs. Bytecode and Rust APIs may still change before 1.0, and untrusted guest code should always be paired with an outer OS/process sandbox.',
      },
    },
    {
      '@type': 'Question',
      name: 'What license is Ibex under?',
      acceptedAnswer: {
        '@type': 'Answer',
        text: 'Ibex is open source under the MIT license, with full source code and benchmark harnesses published at github.com/expo/ibex.',
      },
    },
  ],
};

const safeJsonLd = (obj) => JSON.stringify(obj).replaceAll('<', '\\u003c');

const socialTags = [
  `<link rel="canonical" href="${SITE_URL}/">`,
  `<link rel="icon" type="image/svg+xml" href="/favicon.svg">`,
  `<meta property="og:type" content="website">`,
  `<meta property="og:site_name" content="Ibex by Expo">`,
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
  `<script type="application/ld+json">${safeJsonLd(softwareJsonLd)}</script>`,
  `<script type="application/ld+json">${safeJsonLd(faqJsonLd)}</script>`,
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

console.log('Injected OpenGraph, Twitter Card, JSON-LD, favicon, and copied robots.txt, sitemap.xml, llms.txt into dist/');
