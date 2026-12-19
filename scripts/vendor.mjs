// Copies KaTeX's browser build into ui/vendor so the app works offline.
import { cpSync, mkdirSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const src = join(root, "node_modules", "katex", "dist");
const dst = join(root, "ui", "vendor", "katex");
rmSync(dst, { recursive: true, force: true });
mkdirSync(dst, { recursive: true });
for (const f of ["katex.min.js", "katex.min.css"]) cpSync(join(src, f), join(dst, f));
cpSync(join(src, "fonts"), join(dst, "fonts"), { recursive: true });
console.log("KaTeX copied to ui/vendor/katex");
