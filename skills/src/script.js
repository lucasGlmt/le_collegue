"use strict";
// What scripts can use, besides JavaScript itself. `host` holds what the server provides.
(host => {
  const show = value =>
    typeof value === "string" ? value : JSON.stringify(value) ?? String(value);
  const print = (...values) => host.print(values.map(show).join(" "));

  // Cuts a CSV text into rows of texts.
  const parse = (text, separator) => {
    const rows = [];
    let row = [], cell = "", isQuoted = false;
    for (let index = 0; index < text.length; index++) {
      const letter = text[index];
      if (isQuoted) {
        if (letter !== '"') cell += letter;
        else if (text[index + 1] === '"') { cell += '"'; index++; }
        else isQuoted = false;
      } else if (letter === '"' && cell === "") {
        isQuoted = true;
      } else if (letter === separator) {
        row.push(cell);
        cell = "";
      } else if (letter === "\n") {
        row.push(cell);
        rows.push(row);
        row = [];
        cell = "";
      } else if (letter !== "\r" || text[index + 1] !== "\n") {
        cell += letter;
      }
    }
    if (isQuoted) throw new Error("a quote is never closed in this CSV");
    if (cell !== "" || row.length > 0) {
      row.push(cell);
      rows.push(row);
    }
    // Blank lines hold nothing.
    return rows.filter(row => row.length > 1 || row[0].trim() !== "");
  };

  // The separator that is the most frequent in the first line, out of the quotes.
  const separatorOf = text => {
    const line = text.trimStart().split("\n", 1)[0].replace(/"[^"]*"/g, "");
    const count = separator => line.split(separator).length;
    return [";", "\t", ",", "|"].reduce((a, b) => (count(b) > count(a) ? b : a));
  };

  const table = (path, option) => {
    if (/\.xlsx$/i.test(path)) return JSON.parse(host.sheet(path, option ?? ""));
    const text = host.read(path);
    return parse(text, option ?? separatorOf(text));
  };

  const number = (text, decimal) => {
    if (typeof text === "number") return text;
    const refuse = why => {
      throw new Error(`${why}: ${JSON.stringify(text)}`);
    };
    let digits = String(text ?? "").replace(/[\s'’€$£]/g, "").replace("−", "-");
    if (decimal === undefined) {
      const comma = digits.lastIndexOf(","), dot = digits.lastIndexOf(".");
      if (comma >= 0 && dot >= 0) decimal = comma > dot ? "," : ".";
      else if (digits.split(",").length > 2) decimal = ".";
      else if (digits.split(".").length > 2) decimal = ",";
      else if (/^[+-]?[1-9]\d{0,2},\d{3}$/.test(digits))
        refuse('give the decimal separator, as in number(text, ",")');
      else decimal = comma >= 0 ? "," : ".";
    }
    digits = digits.replaceAll(decimal === "," ? "." : ",", "").replace(decimal, ".");
    if (!/^[+-]?(\d+\.?\d*|\.\d+)$/.test(digits)) refuse("this is not a number");
    return Number(digits);
  };

  Object.assign(globalThis, {
    print,
    console: { log: print },
    files: (folder = "") => JSON.parse(host.files(folder)),
    read: path => host.read(path),
    sheets: path => JSON.parse(host.sheets(path)),
    table,
    number,
  });
  return show;
})
