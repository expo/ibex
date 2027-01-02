// After a time, a word that means nothing makes the text no date. Here 10 p.m. must not become 10 in the morning.
console.log(Date.parse('10:00 p.m. Jan 5 2020 GMT'), Date.parse('10:00 CET, 5 January 2020'))
