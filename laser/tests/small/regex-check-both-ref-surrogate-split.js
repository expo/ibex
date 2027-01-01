// In /u mode, backreferences (R_REF / R_REFB) can split a surrogate pair in the input.
console.log("ref u:", /(\ud801)x\1/u.exec("\ud801x\ud801\udc00"));
console.log("ref iu:", /(\ud801)x\1/iu.exec("\ud801x\ud801\udc00"));
console.log("ref+trail u:", /(\ud801)x\1\udc00/u.exec("\ud801x\ud801\udc00"));
console.log("refb u:", /(\udc00).*(?<=\1)x/u.exec("\udc00\ud801\udc00x"));
console.log("refb iu:", /(\udc00).*(?<=\1)x/iu.exec("\udc00\ud801\udc00x"));
console.log("refb2 u:", /(?<=\1x(\udc00))/u.exec("\ud801\udc00x\udc00"));
