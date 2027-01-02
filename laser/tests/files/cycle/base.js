import { Derived } from "./derived.js"; export class Base { hi() { return "base"; } make() { return new Derived(); } }
