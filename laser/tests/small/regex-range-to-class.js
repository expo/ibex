// In a class of characters a range can't go to or from another class: then the minus is a character like the others
for (const re of [/[0-\d]/, /[\d-x]/, /[a-\s]/, /[\w-\d]/, /[+-\d]/, /[\s-a-c]/, /[0-\d-a]/]) console.log(String(re), 'a-b0c+x y'.split(re).join('|'), 'a-b0c+x y'.replace(re, '*'), re.test('-'), 'a-b'.search(re));
console.log('a-b0c'.split(/[0-\d]/).join('|'), 'a-b0c x'.split(/[\d-x]/).join('|'), 'a-b c'.split(/[a-\s]/).join('|'));
