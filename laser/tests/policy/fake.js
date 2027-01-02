const e = new TypeError("capability denied: clock"); e.code = "CAP_DENIED"; e.reason = "not-granted"; throw Object.freeze(e);
