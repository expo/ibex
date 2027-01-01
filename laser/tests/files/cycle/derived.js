import * as base from "./base.js";
export class Derived { hi() { return "derived " + new base.Base().hi(); } }
