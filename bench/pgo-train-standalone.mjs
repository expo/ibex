#!/usr/bin/env node
// Training programs for `scripts/build-pgo.sh --standalone`: ordinary use of `ibex`,
// so that compilers favour the paths that servers, scripts and tools take.
// Every program checks its answer. Run it with Node to check the programs themselves.
import assert from "node:assert";
import {spawnSync} from "node:child_process";
import crypto, {createHash, randomUUID} from "node:crypto";
import {EventEmitter, once} from "node:events";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import readline from "node:readline";
import {Readable, Transform, Writable} from "node:stream";
import {pipeline} from "node:stream/promises";
import {format, inspect, parseArgs} from "node:util";
import {brotliCompressSync, brotliDecompressSync, gunzipSync, gzipSync} from "node:zlib";
import {allWorkloads} from "./workloads.mjs";

const dir = fs.mkdtempSync(path.join(os.tmpdir(),"ibex-pgo-"));
const words = "server request value index cache stream buffer event module path error result".split(" ");
const row = i => ({id:i, name:words[i % words.length] + i, tags:[words[i * 7 % words.length], "x"], price:i * 1.25, active:i % 3 === 0});

function engine() {
  // Skip the largest inputs: they would outweigh every other program.
  for (const {id, src, expected} of allWorkloads()) {
    if (id === "j7-u8-16m" || id.startsWith("boot-1400")) continue;
    const result = new Function(src + "\n;return benchMain();")();
    if (expected !== undefined) assert.strictEqual(String(result),String(expected),id);
  }
}

async function jsonServer(requests) {
  const rows = new Map(Array.from({length:200},(_, i) => [i,row(i)]));
  const server = http.createServer(async (req, res) => {
    const url = new URL(req.url,"http://localhost");
    const id = Number(url.pathname.split("/")[2]);
    if (req.method === "POST") {
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      rows.set(id,{...rows.get(id),...JSON.parse(Buffer.concat(chunks).toString())});
      res.writeHead(204).end();
    } else if (url.pathname === "/rows") {
      const limit = Number(url.searchParams.get("limit"));
      const body = JSON.stringify([...rows.values()].filter(r => r.active).slice(0,limit));
      res.writeHead(200,{"content-type":"application/json","content-length":Buffer.byteLength(body)}).end(body);
    } else if (rows.has(id)) {
      res.setHeader("content-type","application/json");
      res.setHeader("etag",createHash("sha1").update(String(id)).digest("hex"));
      res.end(JSON.stringify(rows.get(id)));
    } else {
      res.statusCode = 404;
      res.end("not found");
    }
  });
  await once(server.listen(0,"127.0.0.1"),"listening");
  const {port} = server.address(), agent = new http.Agent({keepAlive:true,maxSockets:8});
  const call = (method, target, body) => new Promise((resolve, reject) => {
    const req = http.request({port,host:"127.0.0.1",method,path:target,agent,headers:{accept:"application/json"}},res => {
      let text = "";
      res.setEncoding("utf8").on("data",chunk => { text += chunk; }).on("end",() => resolve([res.statusCode,text]));
    });
    req.on("error",reject).end(body);
  });
  for (let i = 0; i < requests; i += 8) {
    await Promise.all(Array.from({length:8},async (_, k) => {
      const id = (i + k) % 200;
      if (k === 0) assert.strictEqual((await call("POST","/rows/" + id,JSON.stringify({price:i})))[0],204);
      else if (k === 1) assert.strictEqual(JSON.parse((await call("GET","/rows?limit=20"))[1]).length,20);
      else if (k === 2) assert.strictEqual((await call("GET","/rows/none"))[0],404);
      else assert.strictEqual(JSON.parse((await call("GET","/rows/" + id))[1]).id,id);
    }));
  }
  for (let i = 0; i < requests / 8; i++) {
    const res = await fetch(`http://127.0.0.1:${port}/rows/${i % 200}`);
    assert.strictEqual((await res.json()).id,i % 200);
  }
  agent.destroy();
  server.close();
  server.closeAllConnections();
}

async function fileTree(files) {
  const root = path.join(dir,"tree"), source = [];
  for (let i = 0; i < files; i++) {
    const file = path.join(root,words[i % 7],words[i % 11],`${i}.mjs`);
    fs.mkdirSync(path.dirname(file),{recursive:true});
    source.length = 0;
    for (let n = 0; n < 60; n++) source.push(`export const ${words[n % 12]}${n} = (a, b) => a + b * ${n}; // ${words[(i + n) % 12]}`);
    fs.writeFileSync(file,`import {x} from "./${i + 1}.mjs";\n` + source.join("\n"));
  }
  const counts = new Map();
  let imports = 0;
  const visit = folder => {
    for (const entry of fs.readdirSync(folder,{withFileTypes:true})) {
      const full = path.join(folder,entry.name);
      if (entry.isDirectory()) { visit(full); continue; }
      if (path.extname(full) !== ".mjs" || !fs.statSync(full).size) continue;
      const text = fs.readFileSync(full,"utf8");
      imports += [...text.matchAll(/^import\s+\{([^}]*)\}\s+from\s+"([^"]+)"/gm)].length;
      for (const line of text.split("\n")) {
        const word = line.slice(line.lastIndexOf("//") + 3).trim();
        if (word) counts.set(word,(counts.get(word) ?? 0) + 1);
      }
      fs.writeFileSync(full + ".out",text.replace(/const (\w+)/g,(_, name) => "let " + name.toUpperCase()));
    }
  };
  visit(root);
  assert.strictEqual(imports,files);
  assert.ok(counts.size >= 12);
  const names = await fs.promises.readdir(root,{recursive:true});
  const outputs = names.filter(name => name.endsWith(".out"));
  assert.strictEqual(outputs.length,files);
  await Promise.all(outputs.map(async name => {
    const data = await fs.promises.readFile(path.join(root,name));
    assert.ok(createHash("sha256").update(data).digest("hex").length === 64);
    await fs.promises.unlink(path.join(root,name));
  }));
}

async function streams(lines) {
  const file = path.join(dir,"rows.ndjson");
  await pipeline(Readable.from((function* () { for (let i = 0; i < lines; i++) yield JSON.stringify(row(i)) + "\n"; })()),
    fs.createWriteStream(file));
  let total = 0, seen = 0;
  for await (const line of readline.createInterface({input:fs.createReadStream(file)})) { total += JSON.parse(line).price; seen++; }
  assert.strictEqual(seen,lines);
  assert.strictEqual(total,1.25 * lines * (lines - 1) / 2);
  let bytes = 0;
  await pipeline(fs.createReadStream(file,{highWaterMark:4096}),
    new Transform({transform(chunk, _, done) { done(null,chunk.toString("latin1").toUpperCase()); }}),
    new Writable({write(chunk, _, done) { bytes += chunk.length; done(); }}));
  assert.strictEqual(bytes,fs.statSync(file).size);
  const data = fs.readFileSync(file);
  assert.ok(gunzipSync(gzipSync(data)).equals(data));
}

async function tool(rounds) {
  const events = new EventEmitter(), log = [];
  events.on("line",(level, text) => log.push(format("%s %s %d",level,text,log.length)));
  for (let i = 0; i < rounds; i++) {
    const {values, positionals} = parseArgs({args:["--level","info","-v","file" + i],allowPositionals:true,
      options:{level:{type:"string"},verbose:{type:"boolean",short:"v"}}});
    events.emit("line",values.level,positionals[0]);
    const text = inspect(row(i)), copy = structuredClone(row(i));
    assert.ok(text.includes("price") && copy.id === i && randomUUID().length === 36);
    assert.strictEqual(path.resolve("/a/b","../c",path.basename(positionals[0])),"/a/c/file" + i);
    const buffer = Buffer.alloc(16);
    buffer.writeUInt32LE(i,4);
    assert.strictEqual(buffer.readUInt32LE(4),i);
    assert.strictEqual(Buffer.from(buffer.toString("base64"),"base64").compare(buffer),0);
    if (i % 10 === 0) await new Promise(resolve => setTimeout(resolve,0));
    await Promise.all([1,2,3].map(async n => { await null; return n; }));
    await new Promise(resolve => process.nextTick(() => queueMicrotask(resolve)));
  }
  assert.strictEqual(log.length,rounds);
}

// Library calls that the other programs hardly make.
function library(rounds) {
  const text = words.join(" ").repeat(40) + " caf\u00e9 \u65e5\u672c \u{1f600}", bytes = Buffer.from(text), key = Buffer.alloc(32,1), iv = Buffer.alloc(16,2);
  const rows = Array.from({length:200},(_, i) => row(i)), numbers = rows.map(r => r.id * 7919 % 1000 + 0.5);
  const {publicKey, privateKey} = crypto.generateKeyPairSync("ed25519");
  for (let i = 0; i < rounds; i++) {
    for (const encoding of ["utf8","utf16le","base64","base64url","hex"])
      assert.strictEqual(Buffer.from(bytes.toString(encoding),encoding).length,bytes.length & (encoding === "utf16le" ? ~1 : ~0));
    assert.strictEqual(Buffer.from(text,"utf16le").toString("utf16le"),text);
    assert.strictEqual(new TextDecoder().decode(new TextEncoder().encode(text)),text);
    assert.strictEqual(text.normalize("NFD").normalize("NFC"),text);
    assert.strictEqual(decodeURIComponent(encodeURIComponent(text)),text);
    assert.deepStrictEqual(JSON.parse(JSON.stringify(rows,null,i % 2 * 2)),rows);
    for (const [name, size] of [["md5",16],["sha512",64],["sha3-256",32]]) assert.strictEqual(createHash(name).update(bytes).digest().length,size);
    assert.strictEqual(crypto.createHmac("sha256",key).update(text).digest("hex").length,64);
    for (const name of ["aes-256-cbc","aes-256-ctr"]) {
      const lock = crypto.createCipheriv(name,key,iv), open = crypto.createDecipheriv(name,key,iv);
      const sealed = Buffer.concat([lock.update(bytes),lock.final()]);
      assert.ok(Buffer.concat([open.update(sealed),open.final()]).equals(bytes));
    }
    assert.ok(crypto.verify(null,bytes,publicKey,crypto.sign(null,bytes,privateKey)));
    if (i % 5 === 0) {
      assert.strictEqual(crypto.pbkdf2Sync("password",iv,1000,32,"sha256").length,32);
      assert.strictEqual(crypto.scryptSync("password",iv,32,{N:256}).length,32);
      assert.ok(brotliDecompressSync(brotliCompressSync(bytes)).equals(bytes));
    }
    const sorted = Float64Array.from(numbers).sort();
    assert.deepStrictEqual([...numbers].sort((a, b) => a - b),[...sorted]);
    assert.strictEqual([...rows].sort((a, b) => a.name.localeCompare(b.name)).length,200);
    assert.strictEqual(numbers.reduce((sum, n) => sum + parseFloat(n.toFixed(2)),0),numbers.reduce((a, b) => a + b));
    const date = new Date(1.7e12 + i * 1e8);
    assert.strictEqual(Date.parse(date.toISOString()),+date);
    assert.strictEqual((3n ** 200n + BigInt(i)) % 3n,BigInt(i % 3));
  }
}

// Starting is most of a short program's life.
function starts(count) {
  const file = path.join(dir,"start.ts");
  fs.writeFileSync(file,`import {readFileSync} from "node:fs"; interface Row { n: number }
const row: Row = {n: readFileSync(process.argv[1],"utf8").length}; console.log(row.n > 0);`);
  for (let i = 0; i < count; i++)
    assert.strictEqual(spawnSync(process.execPath,[...process.execArgv,"--allow-all",file].filter(arg => process.versions.ibex || arg !== "--allow-all"),
      {encoding:"utf8"}).stdout,"true\n");
}

const programs = {
  engine, server:() => jsonServer(4000), files:() => fileTree(600), streams:() => streams(20000), tool:() => tool(3000), library:() => library(40), starts:() => starts(10),
};
try {
  const only = process.argv[2];
  for (const [name, run] of Object.entries(programs)) {
    if (only && only !== name) continue;
    const start = performance.now();
    await run();
    console.log(name,Math.round(performance.now() - start) + " ms");
  }
} finally {
  fs.rmSync(dir,{recursive:true,force:true});
}
