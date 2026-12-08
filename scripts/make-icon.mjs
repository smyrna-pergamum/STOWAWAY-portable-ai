// Renders assets/icon.svg to assets/icon-1024.png for `tauri icon`.
import { Resvg } from "@resvg/resvg-js";
import fs from "node:fs";
const svg = fs.readFileSync(new URL("../assets/icon.svg", import.meta.url), "utf8");
const png = new Resvg(svg, { fitTo: { mode: "width", value: 1024 } }).render().asPng();
fs.writeFileSync(new URL("../assets/icon-1024.png", import.meta.url), png);
console.log("assets/icon-1024.png", png.length, "bytes");
