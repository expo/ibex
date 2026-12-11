// Opt-in `node:sqlite` (`DatabaseSync`, `StatementSync`) shim compiled into `cli_sqlite.ibc`
// ONLY when the `sqlite` feature is enabled (0 bytes in cli/crypto/net stubs).

export function init(bridge, _handle) {
  const mods = globalThis.__ibex_node_modules;
  if (!bridge.sqliteOpen) return;

  const ArrayIsArray = Array.isArray;
  const ArrayBufferIsView = ArrayBuffer.isView;
  const ObjectKeys = Object.keys;

  function isNamedObj(a0) {
    return (
      a0 !== null &&
      typeof a0 === "object" &&
      !ArrayIsArray(a0) &&
      !ArrayBufferIsView(a0) &&
      !(a0 instanceof ArrayBuffer)
    );
  }

  class StatementSync {
    constructor(db, sql, stmtId) {
      this._db = db;
      this._sql = String(sql);
      // When the per-connection cached statement table is full, `stmtId` is `null` and we pass `_sql` directly.
      this._stmtId = stmtId === null || stmtId === undefined ? this._sql : stmtId;
    }
    get sourceSQL() {
      return this._sql;
    }
    // Zero-rest-array fast paths for 0..=8 positional parameters (mode: 0=none, 1=pos1, 2=posN-direct, 3=posArr, 4=named).
    run(a0, a1, a2, a3, a4, a5, a6, a7) {
      const id = this._db._ensureOpen();
      const n = __ibex_argc();
      if (n === 0) return bridge.sqliteRun(id, this._stmtId, 0);
      if (n === 1) {
        if (isNamedObj(a0)) {
          const keys = ObjectKeys(a0);
          const vals = [];
          for (let i = 0; i < keys.length; i++) vals.push(a0[keys[i]]);
          return bridge.sqliteRun(id, this._stmtId, 4, keys, vals);
        }
        return bridge.sqliteRun(id, this._stmtId, 1, a0);
      }
      if (n === 2) return bridge.sqliteRun(id, this._stmtId, 2, a0, a1);
      if (n === 3) return bridge.sqliteRun(id, this._stmtId, 2, a0, a1, a2);
      if (n === 4) return bridge.sqliteRun(id, this._stmtId, 2, a0, a1, a2, a3);
      if (n === 5) return bridge.sqliteRun(id, this._stmtId, 2, a0, a1, a2, a3, a4);
      if (n === 6) return bridge.sqliteRun(id, this._stmtId, 2, a0, a1, a2, a3, a4, a5);
      if (n === 7) return bridge.sqliteRun(id, this._stmtId, 2, a0, a1, a2, a3, a4, a5, a6);
      if (n === 8) return bridge.sqliteRun(id, this._stmtId, 2, a0, a1, a2, a3, a4, a5, a6, a7);
      const all = [];
      for (let i = 0; i < n; i++) all.push(arguments[i]);
      return bridge.sqliteRun(id, this._stmtId, 3, null, all);
    }
    get(a0, a1, a2, a3, a4, a5, a6, a7) {
      const id = this._db._ensureOpen();
      const n = __ibex_argc();
      if (n === 0) return bridge.sqliteGet(id, this._stmtId, 0);
      if (n === 1) {
        if (isNamedObj(a0)) {
          const keys = ObjectKeys(a0);
          const vals = [];
          for (let i = 0; i < keys.length; i++) vals.push(a0[keys[i]]);
          return bridge.sqliteGet(id, this._stmtId, 4, keys, vals);
        }
        return bridge.sqliteGet(id, this._stmtId, 1, a0);
      }
      if (n === 2) return bridge.sqliteGet(id, this._stmtId, 2, a0, a1);
      if (n === 3) return bridge.sqliteGet(id, this._stmtId, 2, a0, a1, a2);
      if (n === 4) return bridge.sqliteGet(id, this._stmtId, 2, a0, a1, a2, a3);
      if (n === 5) return bridge.sqliteGet(id, this._stmtId, 2, a0, a1, a2, a3, a4);
      if (n === 6) return bridge.sqliteGet(id, this._stmtId, 2, a0, a1, a2, a3, a4, a5);
      if (n === 7) return bridge.sqliteGet(id, this._stmtId, 2, a0, a1, a2, a3, a4, a5, a6);
      if (n === 8) return bridge.sqliteGet(id, this._stmtId, 2, a0, a1, a2, a3, a4, a5, a6, a7);
      const all = [];
      for (let i = 0; i < n; i++) all.push(arguments[i]);
      return bridge.sqliteGet(id, this._stmtId, 3, null, all);
    }
    all(a0, a1, a2, a3, a4, a5, a6, a7) {
      const id = this._db._ensureOpen();
      const n = __ibex_argc();
      if (n === 0) return bridge.sqliteAll(id, this._stmtId, 0);
      if (n === 1) {
        if (isNamedObj(a0)) {
          const keys = ObjectKeys(a0);
          const vals = [];
          for (let i = 0; i < keys.length; i++) vals.push(a0[keys[i]]);
          return bridge.sqliteAll(id, this._stmtId, 4, keys, vals);
        }
        return bridge.sqliteAll(id, this._stmtId, 1, a0);
      }
      if (n === 2) return bridge.sqliteAll(id, this._stmtId, 2, a0, a1);
      if (n === 3) return bridge.sqliteAll(id, this._stmtId, 2, a0, a1, a2);
      if (n === 4) return bridge.sqliteAll(id, this._stmtId, 2, a0, a1, a2, a3);
      if (n === 5) return bridge.sqliteAll(id, this._stmtId, 2, a0, a1, a2, a3, a4);
      if (n === 6) return bridge.sqliteAll(id, this._stmtId, 2, a0, a1, a2, a3, a4, a5);
      if (n === 7) return bridge.sqliteAll(id, this._stmtId, 2, a0, a1, a2, a3, a4, a5, a6);
      if (n === 8) return bridge.sqliteAll(id, this._stmtId, 2, a0, a1, a2, a3, a4, a5, a6, a7);
      const all = [];
      for (let i = 0; i < n; i++) all.push(arguments[i]);
      return bridge.sqliteAll(id, this._stmtId, 3, null, all);
    }
    iterate(...args) {
      return this.all(...args)[Symbol.iterator]();
    }
  }

  class DatabaseSync {
    constructor(location, options) {
      const opts = options || {};
      this._location = String(location);
      this._readOnly = Boolean(opts.readOnly);
      this._id = 0;
      if (opts.open !== false) {
        this.open();
      }
    }
    get isOpen() {
      return this._id !== 0;
    }
    location() {
      return this._location;
    }
    _ensureOpen() {
      if (this._id === 0) {
        throw new Error("ERR_SQLITE_ERROR: database is not open");
      }
      return this._id;
    }
    open() {
      if (this._id !== 0) {
        throw new Error("ERR_SQLITE_ERROR: database is already open");
      }
      this._id = bridge.sqliteOpen(this._location, this._readOnly);
    }
    close() {
      if (this._id === 0) return;
      const id = this._id;
      this._id = 0;
      bridge.sqliteClose(id);
    }
    exec(sql) {
      const id = this._ensureOpen();
      bridge.sqliteExec(id, String(sql));
    }
    prepare(sql) {
      const id = this._ensureOpen();
      const s = String(sql);
      const stmtId = bridge.sqlitePrepare(id, s);
      return new StatementSync(this, s, stmtId);
    }
  }

  const sqliteMod = {
    DatabaseSync,
    StatementSync,
  };
  sqliteMod.default = sqliteMod;
  mods["node:sqlite"] = sqliteMod;
}
