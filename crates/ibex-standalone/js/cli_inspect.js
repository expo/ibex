// @ref LLP 0019.003#3-built-in-identity-and-discovery — keep Node's
// terminal conventions separate from the VM's bounded object inspector.
export function init(host, handle) {
  const ctx = handle._ctx;
  const processEnv = ctx.proc.env;
  const defaults = Object.seal({
    showHidden:false, depth:2, colors:false, customInspect:true, showProxy:false,
    maxArrayLength:100, maxStringLength:10000, breakLength:80, compact:3,
    sorted:false, getters:false, numericSeparator:false,
  });
  function checkOptions(options) {
    if (!options || typeof options !== "object" || Array.isArray(options))
      throw ctx.argumentTypeError("options", "object", options);
  }

  function stripVTControlCharacters(str) {
    if (typeof str !== "string") throw ctx.argumentTypeError("str", "string", str);
    // OSC titles and hyperlink targets end with BEL or a string terminator.
    // The visible label lives between the opening and closing OSC records.
    return str.replace(/\x1b\][^\x07\x1b\x9c]*(?:\x07|\x1b\\|\x9c)/g, "")
      .replace(/(?:\x1b\[?|\x9b)[?=>!#()]*[0-9;]*(?:[A-PR-TZcf-nt-u=><~]|[0-9])/g, "");
  }

  // SGR codes are public as inspect.colors. Keep aliases non-enumerable
  // and resolve them on access so a caller can replace a color pair.
  function palette() {
    const table = Object.assign(Object.create(null), {
      reset:[0,0], bold:[1,22], dim:[2,22], italic:[3,23], underline:[4,24],
      blink:[5,25], inverse:[7,27], hidden:[8,28], strikethrough:[9,29], doubleunderline:[21,24],
    });
    const names = ["black","red","green","yellow","blue","magenta","cyan","white"];
    for (const base of [30,40,90,100]) {
      if (base === 90) {
        table.framed = [51,54];
        table.overlined = [53,55];
      }
      const background = base === 40 || base === 100;
      names.forEach((color,i) => {
        let name = base < 90 ? color : i === 0 ? "gray" : color + "Bright";
        if (background) name = "bg" + name[0].toUpperCase() + name.slice(1);
        table[name] = [base+i, background ? 49 : 39];
      });
    }
    const aliases = {
      grey:"gray", blackBright:"gray", bgGrey:"bgGray", bgBlackBright:"bgGray",
      faint:"dim", crossedout:"strikethrough", strikeThrough:"strikethrough",
      crossedOut:"strikethrough", conceal:"hidden", swapColors:"inverse",
      swapcolors:"inverse", doubleUnderline:"doubleunderline",
    };
    for (const [alias, name] of Object.entries(aliases)) {
      Object.defineProperty(table, alias, {
        configurable:true, get() { return this[name]; }, set(value) { this[name] = value; }
      });
    }
    return table;
  }
  const sgr = code => "\x1b[" + code + "m";
  function stylePair(name) {
    if (name === "none") return;
    if (typeof name === "string" && Object.hasOwn(utilInspect.colors,name))
      return utilInspect.colors[name];
    let reason;
    if (typeof name === "string" && name[0] === "#") {
      if (/^#(?:[a-fA-F0-9]{3}|[a-fA-F0-9]{6})$/.test(name)) {
        let hex = name.slice(1);
        if (hex.length === 3) hex = hex.replace(/./g, "$&$&");
        const rgb = parseInt(hex,16);
        return ["38;2;" + (rgb >> 16) + ";" + ((rgb >> 8) & 255) + ";" + (rgb & 255), 39];
      }
      reason = "a valid hex color (#RGB or #RRGGBB)";
    } else {
      reason = "one of: '" + Object.getOwnPropertyNames(utilInspect.colors).join("', '") + "'";
    }
    throw Object.assign(new TypeError("The argument 'format' must be " + reason +
      ". Received " + utilInspect(name)), {code:"ERR_INVALID_ARG_VALUE"});
  }
  function styleEnabled(stream) {
    const env = ctx.proc.env;
    if (env.FORCE_COLOR !== undefined) return ctx.colorDepth(env) > 1;
    return !!stream.isTTY && (!stream.getColorDepth || stream.getColorDepth() > 1);
  }
  function styleText(format, text, options = {}) {
    checkOptions(options);
    if (typeof text !== "string") throw ctx.argumentTypeError("text","string",text);
    const {validateStream = true} = options;
    if (typeof validateStream !== "boolean")
      throw ctx.argumentTypeError("options.validateStream","boolean",validateStream);
    let enabled = true;
    if (validateStream) {
      const stream = options.stream ?? ctx.proc.stdout;
      if (stream !== ctx.proc.stdout && stream !== ctx.proc.stderr && stream !== ctx.proc.stdin &&
          !(stream instanceof ctx.modules["node:stream"].Stream) &&
          !(typeof ReadableStream === "function" && stream instanceof ReadableStream) &&
          !(typeof WritableStream === "function" && stream instanceof WritableStream))
        throw ctx.argumentTypeError("stream","an instance of ReadableStream, WritableStream, or Stream",stream);
      enabled = styleEnabled(stream);
    }
    let prefix = "", suffix = "";
    for (const name of Array.isArray(format) ? format : [format]) {
      const pair = stylePair(name);
      if (!enabled || !pair) continue;
      const open = sgr(pair[0]), close = sgr(pair[1]);
      prefix += open;
      suffix = close + suffix;
      // A nested reset of bold or dim clears both. Keep the reset
      // before restoring the outer intensity. Leave trailing resets alone.
      if (text.includes(close)) {
        const restore = pair[1] === 22 ? close + open : open;
        const end = text.endsWith(close) ? close : "";
        const body = end ? text.slice(0,-end.length) : text;
        text = body.split(close).join(restore) + end;
      }
    }
    return prefix + text + suffix;
  }
  const errorProto = Error.prototype;
  const stacks = ctx.formattedStacks = new WeakMap();
  const stackFormatters = ctx.stackFormatters = new WeakMap();
  // @ref LLP 0019.003#3-built-in-identity-and-discovery — packages also
  // construct errors by inheriting Error.prototype and capturing a stack.
  // Never force a user prepareStackTrace hook or user getter during inspection.
  function errorHeader(value, native = false) {
    if (value === null || typeof value !== "object" || host.isProxy(value)) return;
    const desc = Object.getOwnPropertyDescriptor(value,"message");
    const ownStack = Object.getOwnPropertyDescriptor(value,"stack")?.value;
    if (!native && (typeof ownStack !== "string" || !ownStack) &&
        (desc ? typeof desc.value !== "string" || desc.enumerable : !host.isNativeError(value))) return;
    const msg = typeof desc?.value === "string" ? desc.value : "";
    let name, found = native;
    for (let obj = value, i = 0; obj && i < 32; obj = Object.getPrototypeOf(obj), i++) {
      if (host.isProxy(obj)) break;
      name ??= Object.getOwnPropertyDescriptor(obj,"name");
      if (obj === errorProto) { found = true; break; }
    }
    if (!found) return;
    const stack = Object.getOwnPropertyDescriptor(value,"stack");
    const nullProto = Object.getPrototypeOf(value) === null;
    const rawCached = stack?.value ?? stacks.get(stack?.get);
    let label = typeof name?.value === "string" ? name.value : "Error";
    if (nullProto && !name && typeof rawCached === "string" && rawCached) {
      const m = /^([A-Za-z_$][\w$]*)(?:[:\n]|$)/.exec(rawCached);
      if (m) label = m[1];
    }
    const displayLabel = nullProto ? "["+label+": null prototype]" : label;
    const baseTitle = displayLabel + (msg ? ": " + msg : "");
    const cached = rawCached ?? stackFormatters.get(stack?.get)?.(baseTitle);
    let title = typeof cached === "string" && cached ? cached : baseTitle;
    if (nullProto && title !== baseTitle && title.startsWith(label)) {
      const next = title[label.length];
      if (next === ":" || next === "\n" || next === undefined)
        title = displayLabel + title.slice(label.length);
    }
    return { title, label };
  }
  function errorText(value, text, level = 0) {
    const info = errorHeader(value);
    if (!info) return text;
    const fields = text.indexOf("{");
    const suffix = fields < 0 || text.endsWith("{}") ? "" : " " + text.slice(fields);
    const out = (info.title + suffix).slice(0,32768);
    return level ? out.replace(/\n/g,"\n"+"  ".repeat(level)).slice(0,32768) : out;
  }
  const customInspect = Symbol.for("nodejs.util.inspect.custom");
  const simple = /^[ -&(-[\]-~]*$/, identifier = /^[a-zA-Z_$][\w$]*$/, arrayIndex = /^(0|[1-9]\d*)$/;
  const mapSize = Object.getOwnPropertyDescriptor(Map.prototype,"size").get;
  const setSize = Object.getOwnPropertyDescriptor(Set.prototype,"size").get;
  const dateProto = Date.prototype;
  const dateTime = dateProto.getTime, dateISO = dateProto.toISOString;
  const taProto = Object.getPrototypeOf(Uint8Array.prototype);
  const taLength = Object.getOwnPropertyDescriptor(taProto,"length").get;
  const taTag = Object.getOwnPropertyDescriptor(taProto,Symbol.toStringTag).get;
  const taByteLength = Object.getOwnPropertyDescriptor(taProto,"byteLength").get;
  const taByteOffset = Object.getOwnPropertyDescriptor(taProto,"byteOffset").get;
  const taBuffer = Object.getOwnPropertyDescriptor(taProto,"buffer").get;
  const errorFormatter = Object.getOwnPropertyDescriptor(errorProto,customInspect)?.get;
  function inspectHook(value) {
    const hook = host.inspectHook(value,customInspect);
    if (hook !== undefined || !errorFormatter || !host.isNativeError(value)) return hook;
    // Only the preinstalled getter may run. A shadowing property, even
    // one set to undefined, suppresses the inherited formatter.
    for (let obj = value, i = 0; obj && i < 32; i++, obj = Object.getPrototypeOf(obj)) {
      if (host.isProxy(obj)) return;
      if (obj === errorProto) return errorFormatter();
      if (Object.hasOwn(obj,customInspect)) return;
    }
  }
  // @ref LLP 0019.003#3-built-in-identity-and-discovery — only the standalone
  // host requests a descriptor walk. The VM finishes its inert read before a
  // guest inspector or an explicitly requested getter can run and trigger GC.
  function utilInspect(value, opts, depth, colors) {
    if (typeof value === "number" || typeof value === "bigint") {
      const text = numeric(value,opts?.numericSeparator ?? defaults.numericSeparator);
      return (opts?.colors ?? colors ?? defaults.colors) ? stylize(text,typeof value) : text;
    }
    let options = defaults;
    if (opts && typeof opts === "object") {
      options = {...defaults,...opts};
    } else if (opts !== undefined || depth !== undefined || colors !== undefined) {
      options = {...defaults};
      if (typeof opts === "boolean") options.showHidden = opts;
      if (depth !== undefined) options.depth = depth;
      if (colors !== undefined) options.colors = colors;
    }
    // @ref LLP 0019.003#45-worker-threads — only snapshot the original
    // host-owned environment. Arbitrary proxies must stay opaque.
    if (ctx.standalone && value === processEnv) value = {...processEnv};
    const first = inspectValue(value,options,0,options.customInspect);
    if (typeof first === "string") return first;
    // Allocate traversal state only once we know a JS walk is needed.
    return inspectGraph(value,options === defaults ? {...defaults} : options,first);
  }

  function inspectValue(value,options,level,custom) {
    const object = value !== null && (typeof value === "object" || typeof value === "function");
    const {depth,colors,maxArrayLength,maxStringLength,numericSeparator} = options;
    const breakLength = Number.isNaN(Number(options.breakLength)) ? 80 : Number(options.breakLength);
    const special = options.showHidden || options.getters || options.sorted || options.compact === false || depth < 0;
    const levels = depth === null ? Infinity : (depth ?? defaults.depth)+1-level;
    const items = maxArrayLength === null ? Infinity : maxArrayLength;
    const chars = maxStringLength === null ? Infinity : maxStringLength;
    // Ordinary data has no hooks, proxies, errors or context references, so
    // ask for it first. Undefined means that something needs the full checks.
    if (object && ctx.standalone && !special && !colors) {
      const text = host.inspect(value,levels,false,items,chars,breakLength,!!numericSeparator,undefined,level,customInspect,dateProto);
      if (text !== undefined) return text;
    }
    if (object && custom && host.inspectHook && !host.isProxy(value)) {
      const hook = inspectHook(value);
      if (typeof hook === "function" && hook !== utilInspect) return hook;
    }
    // @ref LLP 0019.003#33-assertions — format each line independently so
    // error comparisons can align the unchanged parts of a multiline value.
    if (typeof value === "string" && value.length <= Math.min(maxStringLength ?? Infinity,32768)) {
      if (options.compact !== true && value.length > Math.max(16,breakLength-level*2-4) && value.includes("\n")) {
        const lines = value.split("\n");
        for (let i = 0; i < lines.length-1; i++) lines[i] += "\n";
        if (lines.at(-1) === "") lines.pop();
        return bounded(lines.map(line => quote(line,colors)).join(" +\n"+"  ".repeat(level+1)));
      }
      if (value.includes("'")) return bounded(quote(value,colors));
    }
    const detailed = level > 0 || special;
    // @ref LLP 0019.003#63-script-contexts — only the owning VM can
    // inspect a collection's slots without invoking the reference traps.
    const ref = object && ctx.contextReference?.(value);
    if (ref && !ref.proxy) return ref.inspect([
      levels, !!colors,
      maxArrayLength ?? Infinity, maxStringLength ?? Infinity, breakLength, !!numericSeparator,
    ]);
    const result = host.inspect(value,levels,!!colors,items,chars,
      breakLength,!!numericSeparator,ctx.standalone && object ? !!detailed : undefined);
    if (typeof result !== "string") return result;
    const text = object ? errorText(value,result,level) : result;
    return colors ? text.replace(/\x1b\[(\d+)m([^\x1b]*)\x1b\[0m/g,
      (_,code,s)=>"\x1b["+code+"m"+s+"\x1b["+(code==="1"?"22":"39")+"m") : text;
  }

  function quote(value,colors) {
    let text = host.inspect(value,0,false,0,32768);
    if (value.includes("'") && text.endsWith("'")) {
      const mark = !value.includes('"') ? '"' :
        !value.includes("`") && !value.includes("${") ? "`" : "";
      if (mark) text = mark + text.slice(1,-1).replace(/\\'/g,"'") + mark;
    }
    return colors ? stylize(text,"string") : text;
  }

  function inspectGraph(value,options,first) {
    const {showHidden, getters, customInspect, sorted, compact, depth = defaults.depth} = options;
    const colors = !!options.colors;
    const maxDepth = Number.isNaN(Number(depth)) ? 2 : Math.min(63, depth ?? Infinity);
    const items = Math.max(0,Math.min(10000,options.maxArrayLength ?? Infinity));
    const width = Number.isNaN(Number(options.breakLength)) ? 80 : Number(options.breakLength);
    const paint = colors ? stylize : String;
    const active = new Set(), references = new Map();
    let nodes = 2048, remaining = 65536;

    const separate = options.numericSeparator, plain = Math.min(64,options.maxStringLength ?? 64);
    function render(val, level, result) {
      if (--nodes < 0 || remaining <= 0) return "...";
      // Most leaves need no host call. Colors, long strings and strings with
      // quotes, escapes or other scripts take the general path.
      if (!colors) {
        if (typeof val === "number") return numeric(val,separate);
        if (val == null || typeof val === "boolean") return String(val);
        if (typeof val === "string" && val.length <= plain && simple.test(val)) return "'"+val+"'";
      }
      if (active.has(val)) {
        if (!references.has(val)) references.set(val,references.size+1);
        return paint("[Circular *"+references.get(val)+"]","special");
      }
      if (ctx.standalone && val === processEnv) val = {...processEnv};
      result ??= inspectValue(val,options,level,customInspect);
      if (typeof result === "function") {
        const replacement = Reflect.apply(result,val,[depth === null ? null : depth-level,
          {...options,stylize:paint},utilInspect]);
        if (typeof replacement === "string")
          return replacement.slice(0,32768).replace(/\n/g,"\n"+"  ".repeat(level)).slice(0,32768);
        if (replacement !== val) {
          if (active.size >= 64) return "...";
          active.add(val);
          const text = render(replacement,level);
          active.delete(val);
          return text;
        }
        result = inspectValue(val,options,level,false);
      }
      if (typeof result === "string") return result;
      active.add(val);
      const text = container(val,level,result);
      active.delete(val);
      return text;
    }

    function field(receiver, desc, level) {
      if ("value" in desc) return render(desc.value,level);
      if (!desc.get) return desc.set ? paint("[Setter]","special") : paint("undefined","undefined");
      const kind = desc.set ? "Getter/Setter" : "Getter";
      const label = paint("["+kind+"]","special");
      if (!(getters === true || getters === (desc.set ? "set" : "get"))) return label;
      let value;
      try { value = Reflect.apply(desc.get,receiver,[]); }
      catch (err) {
        return paint("["+kind+":","special")+" <Inspection threw ("+render(err,level)+")>"+paint("]","special");
      }
      const text = render(value,level);
      return value !== null && typeof value === "object" ? label+" "+text :
        paint("["+kind+":","special")+" "+text+paint("]","special");
    }

    function property(key, desc) {
      if (key === "__proto__") return "['__proto__']";
      let name = typeof key === "symbol" ? paint(String(key),"symbol") :
        !desc.enumerable || identifier.test(key) ? key :
        paint(host.inspect(key,0,false,0,32768),"string");
      return desc.enumerable ? name : "["+name+"]";
    }

    const names = new Map();
    function constructorName(proto) {
      let name = names.get(proto);
      if (name === undefined && !names.has(proto)) names.set(proto,name = findName(proto));
      return name;
    }
    function findName(proto) {
      for (let p = proto, n = 0; p && n < 32; p = Object.getPrototypeOf(p), n++) {
        if (host.isProxy(p)) break;
        const ctor = Object.getOwnPropertyDescriptor(p,"constructor")?.value;
        if (typeof ctor !== "function" || host.isProxy(ctor)) continue;
        const name = Object.getOwnPropertyDescriptor(ctor,"name")?.value;
        if (typeof name === "string") return name;
      }
    }
    function findTag(val) {
      for (let p = val, n = 0; p && n < 32; p = Object.getPrototypeOf(p), n++) {
        if (host.isProxy(p)) break;
        const d = Object.getOwnPropertyDescriptor(p,Symbol.toStringTag);
        if (d) return typeof d.value === "string" && d.value ? d.value : undefined;
      }
    }
    // InspectContainer in proc_ops.rs distinguishes ordinary properties
    // from Map/Set collections, Promises, classes and generators without
    // consulting a user tag getter.
    function container(val,level,kind) {
      const array = Array.isArray(val), fn = typeof val === "function";
      const proto = Object.getPrototypeOf(val);
      const name = constructorName(proto);
      const isCollection = kind === 1 || kind === 2;
      const cursor = kind >= 3 && kind <= 6;
      const isPromise = kind === 9;
      const isGenerator = kind === 11;
      const isDate = kind === 15;
      const isRegExp = kind === 16;
      const isTypedArray = kind === 17;
      const errInfo = kind === 18 ? errorHeader(val,true) : kind === 0 && !array && !fn ? errorHeader(val) : undefined;
      const genTag = isGenerator ? findTag(val) : undefined;
      const taBase = isTypedArray ? Reflect.apply(taTag,val,[]) : "";
      const size = array ? val.length : isTypedArray ? Reflect.apply(taLength,val,[]) :
        isCollection ? Reflect.apply(kind === 1 ? mapSize : setSize,val,[]) : 0;
      let tag = "";
      if (fn) {
        const label = Object.getOwnPropertyDescriptor(val,"name")?.value;
        if (kind === 10) {
          const sup = proto;
          const supName = typeof sup === "function" && sup !== Function.prototype && !host.isProxy(sup)
            ? Object.getOwnPropertyDescriptor(sup,"name")?.value : "";
          const cls = typeof label === "string" && label ? label : "(anonymous)";
          const ext = !proto ? " extends [null prototype]" :
            typeof supName === "string" && supName ? " extends "+supName : "";
          tag = "[class "+cls+ext+"]";
        } else {
          const fnKind = kind === 12 ? "AsyncFunction" : kind === 13 ? "GeneratorFunction" :
            kind === 14 ? "AsyncGeneratorFunction" : "Function";
          const nullTag = !proto ? " (null prototype)" : "";
          tag = typeof label === "string" && label
            ? "["+fnKind+nullTag+": "+label+"]"
            : "["+fnKind+nullTag+" (anonymous)]";
        }
      } else if (cursor) tag = ["[Map Entries]","[Map Iterator]","[Set Entries]","[Set Iterator]"][kind-3];
      else if (isCollection) {
        const base = kind === 1 ? "Map" : "Set";
        tag = !proto ? "["+base+"("+size+"): null prototype]" :
          name && name !== base ? name+"("+size+") ["+base+"]" : base+"("+size+")";
      } else if (isPromise) {
        tag = !proto ? "[Promise: null prototype]" :
          name && name !== "Promise" ? name+" [Promise]" : "Promise";
      } else if (isDate) {
        const ms = Reflect.apply(dateTime,val,[]);
        const stamp = Number.isNaN(ms) ? "Invalid Date" : Reflect.apply(dateISO,val,[]);
        tag = (!proto ? "[Date: null prototype] " : name && name !== "Date" ? name+" " : "") + stamp;
      } else if (isRegExp) {
        const raw = host.inspect(val,0,false);
        tag = (!proto ? "[RegExp: null prototype] " : name && name !== "RegExp" ? name+" " : "") +
          (colors ? sgr(31)+raw+sgr(39) : raw);
      } else if (isTypedArray) {
        tag = !proto ? "["+taBase+"("+size+"): null prototype]" :
          name && name !== taBase ? name+"("+size+") ["+taBase+"]" : taBase+"("+size+")";
      } else if (errInfo) {
        tag = level ? errInfo.title.replace(/\n/g,"\n"+"  ".repeat(level)).slice(0,32768) : errInfo.title;
      } else if (isGenerator) {
        if (!proto) tag = genTag ? "[Object: null prototype] ["+genTag+"]" : "[Object: null prototype]";
        else tag = (name || "Object") + (genTag && genTag !== name ? " ["+genTag+"]" : "");
      } else if (array) tag = name && name !== "Array" ? name+"("+size+")" : "";
      else if (!proto) tag = "[Object: null prototype]";
      else if (name && name !== "Object") tag = name;

      // Dense indices live outside an array's property slots. Never
      // materialize a key list proportional to the length of a large array.
      let keys;
      if (array || isTypedArray) {
        keys = host.viewNames(val).filter(k => !arrayIndex.test(k) || +k >= size);
        if (array && showHidden) keys.unshift("length");
      } else {
        if (fn && showHidden) Object.getOwnPropertyDescriptor(val,"prototype");
        keys = showHidden ? Object.getOwnPropertyNames(val) : Object.keys(val);
      }
      if (errInfo && !showHidden) {
        keys = keys.filter(k => {
          if (k !== "name" && k !== "message" && k !== "stack") return true;
          const d = Object.getOwnPropertyDescriptor(val,k);
          if (!d || !("value" in d)) return true;
          return typeof d.value === "string" && !errInfo.title.includes(d.value);
        });
      }
      for (const key of Object.getOwnPropertySymbols(val))
        if (showHidden || Object.getOwnPropertyDescriptor(val,key)?.enumerable) keys.push(key);
      if (errInfo && !showHidden) {
        if (Object.hasOwn(val,"cause") && !keys.includes("cause")) keys.push("cause");
        if (Object.hasOwn(val,"errors") && !keys.includes("errors")) {
          const d = Object.getOwnPropertyDescriptor(val,"errors");
          if (d && "value" in d && Array.isArray(d.value)) keys.push("errors");
        }
        if (Object.hasOwn(val,"error") && !keys.includes("error")) keys.push("error");
        if (Object.hasOwn(val,"suppressed") && !keys.includes("suppressed")) keys.push("suppressed");
      }
      if (isGenerator) {
        keys = keys.filter(k => {
          if (k !== "next" && k !== "return" && k !== "throw" && k !== Symbol.asyncIterator) return true;
          const d = Object.getOwnPropertyDescriptor(val,k);
          if (!d || typeof d.value !== "function") return true;
          if (k === Symbol.asyncIterator && genTag !== "AsyncGenerator" &&
              Object.getOwnPropertyDescriptor(d.value,"name")?.value !== "[Symbol.iterator]") return true;
          return false;
        });
      }
      if (level > maxDepth && (size || keys.length || cursor || isPromise || isTypedArray && showHidden || isRegExp)) {
        if (fn) return paint(tag,"special");
        if (isRegExp) return tag;
        if (isDate) return paint(!proto ? "[Date: null prototype]" : "["+(name || "Date")+"]","special");
        if (isTypedArray) return paint(!proto ? "["+taBase+": null prototype]" : "["+(name && name !== taBase ? name+" ["+taBase+"]" : taBase)+"]","special");
        if (errInfo) return paint(!proto ? "["+errInfo.label+": null prototype]" : "["+(name && name !== "Object" ? name : errInfo.label)+"]","special");
        if (cursor) return paint(kind <= 4 ? "[Object [Map Iterator]]" : "[Object [Set Iterator]]","special");
        if (isPromise) return paint(!proto ? "[Promise: null prototype]" : "["+(name && name !== "Promise" ? name+" [Promise]" : "Promise")+"]","special");
        if (isCollection) {
          const base = kind === 1 ? "Map" : "Set";
          return paint(!proto ? "["+base+": null prototype]" : "["+(name && name !== base ? name+" ["+base+"]" : base)+"]","special");
        }
        if (isGenerator) return paint("["+tag+"]","special");
        return paint("["+(name || (array ? "Array" : "Object"))+"]","special");
      }
      const fields = [];
      function add(part) {
        remaining -= part.length+2;
        fields.push(part);
      }
      const available = () => nodes > 0 && remaining > 0;
      let taElemCount = 0, taMaxW = 0;
      if (array) {
        // A run of holes consumes one display slot. Bound the scan even
        // when the last occupied index is billions of elements away.
        let index = 0, holes = 0;
        for (; index < size && index < 10000 && fields.length < items && available(); index++) {
          const d = Object.getOwnPropertyDescriptor(val,String(index));
          if (!d) { holes++; continue; }
          if (holes) {
            add(emptyItems(holes));
            holes = 0;
            if (fields.length >= items || !available()) break;
          }
          add(field(val,d,level+1));
        }
        if (holes) add(emptyItems(holes));
        if (index < size) add("... "+(size-index)+" more item"+(size-index===1?"":"s"));
      } else if (isTypedArray) {
        const isBig = taBase.startsWith("Big");
        const isFloat = taBase.startsWith("Float");
        const fastNum = !colors && !separate && !isBig;
        const end = Math.min(size,items,10000);
        let index = 0;
        if (fastNum) {
          for (; index < end && nodes > 0 && remaining > 0; index++) {
            const v = val[index];
            const s = isFloat && v === 0 && 1/v < 0 ? "-0" : "" + v;
            nodes--;
            remaining -= s.length+2;
            if (s.length > taMaxW) taMaxW = s.length;
            fields.push(s);
          }
        } else {
          for (; index < end && available(); index++)
            add(render(val[index],level+1));
        }
        taElemCount = fields.length;
        if (index < size) add("... "+(size-index)+" more item"+(size-index===1?"":"s"));
        if (showHidden && available()) {
          const bpe = taBase.startsWith("Big") || taBase === "Float64Array" ? 8 :
            taBase.includes("32") ? 4 : taBase.includes("16") ? 2 : 1;
          add("[BYTES_PER_ELEMENT]: "+render(bpe,level+1));
          add("[length]: "+render(size,level+1));
          add("[byteLength]: "+render(Reflect.apply(taByteLength,val,[]),level+1));
          add("[byteOffset]: "+render(Reflect.apply(taByteOffset,val,[]),level+1));
          add("[buffer]: "+render(Reflect.apply(taBuffer,val,[]),level+1));
        }
      } else if (isPromise) {
        const info = host.collectionKind(val,true);
        if (!info || info[0] === 0) add(paint("<pending>","special"));
        else if (info[0] === 1) add(render(info[1],level+1));
        else add(paint("<rejected>","special")+" "+render(info[1],level+1));
      } else if (isCollection || cursor) {
        const entries = kind === 1 ? Map.prototype.entries : Set.prototype.values;
        const it = cursor ? host.collectionKind(val,true) ?? [] : Reflect.apply(entries,val,[]);
        let total = size;
        for (const entry of it) {
          if (fields.length >= items || !available()) {
            if (!cursor || total >= 10000) break;
            total++;
            continue;
          }
          if (cursor) total++;
          add(kind === 1 ? render(entry[0],level+1)+" => "+render(entry[1],level+1) : render(entry,level+1));
        }
        const more = total-fields.length;
        if (more > 0) add("... "+more+" more item"+(more===1?"":"s"));
      }
      const indexed = array || isTypedArray ? fields.length : 0;
      let count = 0;
      function append(owner,key) {
        const d = Object.getOwnPropertyDescriptor(owner,key);
        const allowHidden = errInfo && owner === val &&
          (key === "cause" || key === "errors" || key === "error" || key === "suppressed");
        if (!d || !showHidden && !d.enumerable && !allowHidden || owner !== val && typeof d.value === "function") return;
        count++;
        add(property(key,d)+": "+field(val,d,level+1));
      }
      for (let i=0; i<keys.length; i++) {
        if (count >= 64 || !available()) {
          add("... "+(keys.length-i)+" more properties");
          break;
        }
        append(val,keys[i]);
      }
      if (showHidden && !fn && !isCollection && !cursor && !isPromise && !array && !isTypedArray) {
        const seen = new Set(keys);
        for (let p=proto,n=0; p && n<3 && count<64 && available(); n++,p=Object.getPrototypeOf(p)) {
          if (inspectPrototypes.has(p) || host.isProxy(p)) break;
          for (const k of Reflect.ownKeys(p)) {
            if (count>=64 || !available()) break;
            if (k === "constructor" || seen.has(k)) continue;
            seen.add(k);
            append(p,k);
          }
        }
      }
      if (sorted) fields.push(...fields.splice(indexed).sort(typeof sorted === "function" ? sorted : undefined));
      let prefix = tag ? tag+" " : "";
      if (references.has(val)) prefix = paint("<ref *"+references.get(val)+">","special")+" "+prefix;
      const bracketed = array || isTypedArray;
      const open = prefix+(bracketed ? "[" : "{"), close = bracketed ? "]" : "}";
      if (!fields.length) {
        if (fn) return paint(tag,"special");
        if (isDate) return paint(tag,"date");
        if (isRegExp || errInfo) return tag;
        return open+(cursor ? "  " : "")+close;
      }
      const flat = open+" "+fields.join(", ")+" "+close;
      // Node reserves extra space for the enclosing field and punctuation
      // when deciding whether the entries fit on one line.
      if (compact !== false && !flat.includes("\n") &&
          (colors ? stripVTControlCharacters(flat) : flat).length + level*2 + (compact === true ? 0 : 9) <= width) return flat;
      const indent = "\n"+"  ".repeat(level);
      if (isTypedArray && typeof compact === "number" && compact >= 1 && taElemCount > 6) {
        let maxW = taMaxW;
        if (!maxW) {
          for (let i = 0; i < taElemCount; i++) {
            const w = (colors ? stripVTControlCharacters(fields[i]) : fields[i]).length;
            if (w > maxW) maxW = w;
          }
        }
        const avail = Math.max(1,width-(level+1)*2);
        const maxCols = Math.min(Math.max(1,Math.floor((avail+1)/(maxW+2))),compact*4,15);
        const cols = Math.ceil(taElemCount/Math.ceil(taElemCount/maxCols));
        const lines = [];
        for (let i = 0; i < taElemCount; i += cols) {
          let row = "";
          for (let j = i, end = Math.min(i+cols,taElemCount); j < end; j++) {
            const s = fields[j], w = colors ? stripVTControlCharacters(s).length : s.length;
            row += (j > i ? ", " : "") + (maxW > w ? " ".repeat(maxW-w)+s : s);
          }
          lines.push(row);
        }
        for (let i = taElemCount; i < fields.length; i++) lines.push(fields[i]);
        return open+indent+"  "+lines.join(","+indent+"  ")+indent+close;
      }
      return open+indent+"  "+fields.join(","+indent+"  ")+indent+close;
    }

    function emptyItems(count) {
      return paint("<"+count+" empty item"+(count === 1 ? "" : "s")+">","undefined");
    }

    return bounded(render(value,0,first));
  }

  function bounded(text) {
    if (text.length <= 8192) return text;
    // Match the VM byte budget even for a large user-supplied hook result.
    let bytes = 0, end = 0, cut = 0;
    for (const ch of text) {
      const cp = ch.codePointAt(0);
      bytes += cp < 128 ? 1 : cp < 2048 ? 2 : cp < 65536 ? 3 : 4;
      if (bytes > 32768) return text.slice(0,cut)+"... [truncated]";
      end += ch.length;
      if (bytes <= 32768-15) cut = end;
    }
    return text;
  }
  utilInspect.custom = customInspect;
  Object.defineProperty(utilInspect,"defaultOptions",{
    get() { return defaults; },
    set(options) { checkOptions(options); Object.assign(defaults,options); }
  });
  utilInspect.colors = palette();
  utilInspect.styles = Object.assign(Object.create(null), {
    special:"cyan", number:"yellow", bigint:"yellow", boolean:"yellow", undefined:"grey",
    null:"bold", string:"green", symbol:"green", date:"magenta", module:"underline",
  });
  function stylize(text, type) {
    const style = utilInspect.styles[type];
    if (typeof style === "function") return style(text);
    const pair = utilInspect.colors[style];
    return pair ? sgr(pair[0]) + text + sgr(pair[1]) : text;
  }
  function numeric(value, separate) {
    if (value === 0 && 1/value < 0) return "-0";
    if (separate) return host.inspect(value, 0, false, 0, 0, 0, true);
    return typeof value === "bigint" ? String(value) + "n" : String(value);
  }
  // %s deliberately allows user conversion. Keep this path separate
  // from inspect(), which must never call an ordinary toString getter.
  const inspectPrototypes = new Set([Object.prototype, Array.prototype, Date.prototype,
    RegExp.prototype, Error.prototype, TypeError.prototype, RangeError.prototype,
    ReferenceError.prototype, SyntaxError.prototype, URIError.prototype, EvalError.prototype,
    AggregateError.prototype, Number.prototype, String.prototype,
    Boolean.prototype, Symbol.prototype, BigInt.prototype,
    ...(typeof SuppressedError === "function" ? [SuppressedError.prototype] : []),
    ...(typeof DOMException === "function" ? [DOMException.prototype] : [])]);
  function hasConversion(value, key) {
    for (let p = value, i = 0; p && i < 64; p = Object.getPrototypeOf(p), i++) {
      if (host.isProxy?.(p)) return false;
      if (Object.hasOwn(p,key)) return !inspectPrototypes.has(p) && typeof value[key] === "function";
    }
    return false;
  }
  const noOptions = Object.freeze({});
  function utilFormat(...args) {
    return formatArgs(noOptions, args);
  }
  function formatWithOptions(opts, ...args) {
    if (opts === null || typeof opts !== "object" || Array.isArray(opts)) {
      const err = new TypeError('The "inspectOptions" argument must be an object');
      err.code = "ERR_INVALID_ARG_TYPE";
      throw err;
    }
    return formatArgs(opts, args);
  }
  function formatArgs(opts, args) {
    const {length} = args;
    if (length === 0) return "";
    let i = 0, text = "";
    if (typeof args[0] === "string") {
      const first = args[i++];
      if (length === 1) return first;
      const separate = opts.numericSeparator ?? defaults.numericSeparator;
      let start = 0;
      for (let at = first.indexOf("%"); at >= 0; at = first.indexOf("%",at)) {
        const kind = first[at+1];
        let part;
        if (kind === "%") part = "%";
        else if (i < length && kind !== undefined && "sdifjoOc".includes(kind)) {
          const v = args[i++];
          part = kind === "s" && typeof v === "string" ? v : conversion(kind,v,opts,separate);
        }
        if (part === undefined) at++;
        else {
          text += first.slice(start,at)+part;
          start = at += 2;
        }
      }
      text += start ? first.slice(start) : first;
    }
    for (; i < length; i++) {
      if (i) text += " ";
      text += typeof args[i] === "string" ? args[i] : utilInspect(args[i], opts);
    }
    return text;
  }
  function conversion(kind, v, opts, separate) {
    if (kind === "c") return "";
    if (kind === "j") {
      try { return String(JSON.stringify(v)); }
      catch (err) {
        if (err instanceof TypeError && /circular|cyclic/i.test(err.message)) return "[Circular]";
        throw err;
      }
    }
    if (kind === "o") return utilInspect(v, { ...opts, showHidden:true, showProxy:true, depth:4 });
    if (kind === "O") return utilInspect(v, opts);
    if (kind === "s") {
      if (v !== null && typeof v === "object") {
        if (hasConversion(v, Symbol.toPrimitive) || hasConversion(v, "toString")) return String(v);
        return utilInspect(v, { ...opts, colors: false, depth: 0 });
      }
      if (typeof v === "number" || typeof v === "bigint") return numeric(v,separate);
      return String(v);
    }
    if (typeof v === "symbol") return "NaN";
    if (typeof v === "bigint" && kind !== "f") return numeric(v,separate);
    return numeric(kind === "d" ? Number(v) : kind === "i" ? parseInt(v) : parseFloat(v),separate);
  }
  ctx.formatters = {utilInspect, utilFormat, formatWithOptions, styleText, stripVTControlCharacters:host.leaf ?
    host.leaf(stripVTControlCharacters,"strip","stripVTControlCharacters") : stripVTControlCharacters};

  // @ref LLP 0019.003#44-child-processes — libuv uses platform error numbers
  // and stable messages. Keep synthetic DNS and stream codes out of node:os.
  let errors;
  function errorTable() {
    if (errors) return errors;
    const numbers = {
      EAI_ADDRFAMILY:3000,EAI_AGAIN:3001,EAI_BADFLAGS:3002,EAI_BADHINTS:3013,
      EAI_CANCELED:3003,EAI_FAIL:3004,EAI_FAMILY:3005,EAI_MEMORY:3006,
      EAI_NODATA:3007,EAI_NONAME:3008,EAI_OVERFLOW:3009,EAI_PROTOCOL:3014,
      EAI_SERVICE:3010,EAI_SOCKTYPE:3011,ECHARSET:4080,ENONET:4056,
      UNKNOWN:4094,EOF:4095,EREMOTEIO:4030,EFTYPE:4028,EUNATCH:4023,
      ...host.constants("uv"), ...host.constants("errno"),
    };
    const messages = {
      E2BIG:"argument list too long", EACCES:"permission denied",
      EADDRINUSE:"address already in use", EADDRNOTAVAIL:"address not available",
      EAFNOSUPPORT:"address family not supported", EAGAIN:"resource temporarily unavailable",
      EAI_ADDRFAMILY:"address family not supported", EAI_AGAIN:"temporary failure",
      EAI_BADFLAGS:"bad ai_flags value", EAI_BADHINTS:"invalid value for hints",
      EAI_CANCELED:"request canceled", EAI_FAIL:"permanent failure",
      EAI_FAMILY:"ai_family not supported", EAI_MEMORY:"out of memory",
      EAI_NODATA:"no address", EAI_NONAME:"unknown node or service",
      EAI_OVERFLOW:"argument buffer overflow", EAI_PROTOCOL:"resolved protocol is unknown",
      EAI_SERVICE:"service not available for socket type", EAI_SOCKTYPE:"socket type not supported",
      EALREADY:"connection already in progress", EBADF:"bad file descriptor",
      EBUSY:"resource busy or locked", ECANCELED:"operation canceled",
      ECHARSET:"invalid Unicode character", ECONNABORTED:"software caused connection abort",
      ECONNREFUSED:"connection refused", ECONNRESET:"connection reset by peer",
      EDESTADDRREQ:"destination address required", EEXIST:"file already exists",
      EFAULT:"bad address in system call argument", EFBIG:"file too large",
      EHOSTUNREACH:"host is unreachable", EINTR:"interrupted system call",
      EINVAL:"invalid argument", EIO:"i/o error", EISCONN:"socket is already connected",
      EISDIR:"illegal operation on a directory", ELOOP:"too many symbolic links encountered",
      EMFILE:"too many open files", EMSGSIZE:"message too long", ENAMETOOLONG:"name too long",
      ENETDOWN:"network is down", ENETUNREACH:"network is unreachable",
      ENFILE:"file table overflow", ENOBUFS:"no buffer space available", ENODEV:"no such device",
      ENOENT:"no such file or directory", ENOMEM:"not enough memory", ENONET:"machine is not on the network",
      ENOPROTOOPT:"protocol not available", ENOSPC:"no space left on device",
      ENOSYS:"function not implemented", ENOTCONN:"socket is not connected",
      ENOTDIR:"not a directory", ENOTEMPTY:"directory not empty",
      ENOTSOCK:"socket operation on non-socket", ENOTSUP:"operation not supported on socket",
      EOVERFLOW:"value too large for defined data type", EPERM:"operation not permitted",
      EPIPE:"broken pipe", EPROTO:"protocol error", EPROTONOSUPPORT:"protocol not supported",
      EPROTOTYPE:"protocol wrong type for socket", ERANGE:"result too large", EROFS:"read-only file system",
      ESHUTDOWN:"cannot send after transport endpoint shutdown", ESPIPE:"invalid seek",
      ESRCH:"no such process", ETIMEDOUT:"connection timed out", ETXTBSY:"text file is busy",
      EXDEV:"cross-device link not permitted", UNKNOWN:"unknown error", EOF:"end of file",
      ENXIO:"no such device or address", EMLINK:"too many links", EHOSTDOWN:"host is down",
      EREMOTEIO:"remote I/O error", ENOTTY:"inappropriate ioctl for device",
      EFTYPE:"inappropriate file type or format", EILSEQ:"illegal byte sequence",
      ESOCKTNOSUPPORT:"socket type not supported", ENODATA:"no data available",
      EUNATCH:"protocol driver not attached", ENOEXEC:"exec format error",
    };
    errors = new Map();
    for (const [name,message] of Object.entries(messages)) {
      if (numbers[name] !== undefined) errors.set(-numbers[name],[name,message]);
    }
    return errors;
  }
  function lookupError(err,index) {
    if (typeof err !== "number") throw Object.assign(new TypeError(
      'The "err" argument must be of type number. Received ' + utilInspect(err)), {code:"ERR_INVALID_ARG_TYPE"});
    if (!Number.isSafeInteger(err) || err >= 0) throw Object.assign(new RangeError(
      'The value of "err" is out of range. It must be a negative integer. Received ' + err), {code:"ERR_OUT_OF_RANGE"});
    return errorTable().get(err)?.[index] ?? "Unknown system error " + err;
  }
  ctx.systemErrors = {
    getSystemErrorName(err) { return lookupError(err,0); },
    getSystemErrorMessage(err) { return lookupError(err,1); },
    getSystemErrorMap() {
      const copy = new Map();
      for (const [n,pair] of errorTable()) copy.set(n,pair.slice());
      return copy;
    },
  };
}
