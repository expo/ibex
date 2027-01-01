import { even, log } from "./even.js";
import { Base } from "./base.js";
import { Derived } from "./derived.js";
console.log(even(10), even(7), log.join());
console.log(new Derived().hi(), new Base().make().hi());
import { early } from "./late.js";
console.log(early);
