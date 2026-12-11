// Opt-in `node:sqlite` (`DatabaseSync`, `StatementSync`) shim compiled into `cli_sqlite.ibc`
// ONLY when the `sqlite` feature is enabled (0 bytes in cli/crypto/net stubs).

export function init(bridge, _handle) {
  const mods = globalThis.__ibex_node_modules;
  if (!bridge.sqliteOpen) return;

  function isNamedObj(a0) {
    return (
      a0 !== null &&
      typeof a0 === "object" &&
      !Array.isArray(a0) &&
      !(a0 instanceof Uint8Array) &&
      !(a0 instanceof ArrayBuffer)
    );
  }

  class StatementSync {
    constructor(db, sql) {
      this._db = db;
      this._sql = String(sql);
    }
    get sourceSQL() {
      return this._sql;
    }
    run(...args) {
      const id = this._db._ensureOpen();
      if (args.length === 0) return bridge.sqliteRun(id, this._sql, false, null, null);
      if (args.length === 1 && isNamedObj(args[0])) {
        const obj = args[0];
        const keys = Object.keys(obj);
        const vals = new Array(keys.length);
        for (let i = 0; i < keys.length; i++) vals[i] = obj[keys[i]];
        return bridge.sqliteRun(id, this._sql, true, keys, vals);
      }
      return bridge.sqliteRun(id, this._sql, false, null, args);
    }
    get(...args) {
      const id = this._db._ensureOpen();
      if (args.length === 0) return bridge.sqliteGet(id, this._sql, false, null, null);
      if (args.length === 1 && isNamedObj(args[0])) {
        const obj = args[0];
        const keys = Object.keys(obj);
        const vals = new Array(keys.length);
        for (let i = 0; i < keys.length; i++) vals[i] = obj[keys[i]];
        return bridge.sqliteGet(id, this._sql, true, keys, vals);
      }
      return bridge.sqliteGet(id, this._sql, false, null, args);
    }
    all(...args) {
      const id = this._db._ensureOpen();
      if (args.length === 0) return bridge.sqliteAll(id, this._sql, false, null, null);
      if (args.length === 1 && isNamedObj(args[0])) {
        const obj = args[0];
        const keys = Object.keys(obj);
        const vals = new Array(keys.length);
        for (let i = 0; i < keys.length; i++) vals[i] = obj[keys[i]];
        return bridge.sqliteAll(id, this._sql, true, keys, vals);
      }
      return bridge.sqliteAll(id, this._sql, false, null, args);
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
      this._ensureOpen();
      return new StatementSync(this, sql);
    }
  }

  const sqliteMod = {
    DatabaseSync,
    StatementSync,
  };
  sqliteMod.default = sqliteMod;
  mods["node:sqlite"] = sqliteMod;
}
