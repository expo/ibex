// A year before 0, with a space instead of the T: 500 becomes a year after 0, and 1 becomes 2001.
console.log(Date.parse('-000500-03-01 12:00Z'), Date.parse('-000001-01-01 10:00Z'))
