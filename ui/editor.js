// The code editor of code cells and scripts: a <textarea> under a highlighted copy of its text
// (the `.highlight` <pre>), so typing, selection, spelling, IME and the system's undo stay the
// browser's own. On top of that: line numbers, matching brackets and block keywords
// (if … end), auto-indent, comment/uncomment and indent/outdent of lines, and find/replace
// across the cells of a notebook. Every edit goes through `insert` (execCommand "insertText"),
// so each one is a step of the textarea's own undo history (Ctrl/⌘ Z, Shift+Ctrl/⌘ Z).
"use strict";

window.NumeraEditor = (function () {
  const escHtml = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

  // ------------------------------------------------------------ tokens
  const KEYWORDS = new Set(("if elseif else end for parfor while do until switch case otherwise try catch function return break continue " +
    "global persistent unwind_protect unwind_protect_cleanup end_unwind_protect end_try_catch endif endfor endwhile endfunction endswitch " +
    "classdef properties methods events enumeration").split(" "));
  const CONSTANTS = new Set("pi Inf inf NaN nan true false eps".split(" "));
  const C_KEYWORDS = new Set(("auto break case char const continue default do double else enum extern float for goto if inline int long " +
    "register restrict return short signed sizeof static struct switch typedef union unsigned void volatile while _Bool bool true false NULL " +
    "int8_t int16_t int32_t int64_t uint8_t uint16_t uint32_t uint64_t size_t").split(" "));

  // A token: { from, to, c } with c the class ("kw", "num", "str", "com", "fn", "const",
  // "op", "br" for a bracket) or "" for the rest.
  function tokens(src, lang = "numera", functions = new Set()) {
    if (lang === "text") return [{ from: 0, to: src.length, c: "" }];
    return lang === "c" ? tokensC(src) : tokensNumera(src, functions);
  }

  function tokensNumera(src, functions) {
    // %{ … %} block comments (on lines of their own), comments, "…" (with "" or \ escapes),
    // numbers (hex, exponent, imaginary), names, '…' (a string, or a transpose after a
    // value), ... continuation, brackets, operators, anything else
    const re = /(^[ \t]*%\{[ \t]*$[\s\S]*?(?:^[ \t]*%\}[ \t]*$|(?![\s\S])))|(%[^\n]*|#[^\n]*|\.\.\.[^\n]*)|("(?:[^"\\\n]|\\.|"")*"?)|((?:\b0[xX][\da-fA-F]+|(?:\b\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?)[ij]?)|([A-Za-z_]\w*)|('(?:[^'\n]|'')*'?)|([()[\]{}])|(\.?[*/\\^']|[-+<>=~!&|:@]+|\.)|([\s\S])/gm;
    const out = [];
    let prev = ""; // the last token that is not white space: is a ' a transpose?
    re.lastIndex = 0;
    for (let m; (m = re.exec(src)); ) {
      const [tok, block, com, dstr, num, id, sstr, br, op] = m;
      let from = m.index;
      let c = "";
      if (block || com) c = "com";
      else if (dstr) c = "str";
      else if (num) c = "num";
      else if (id) {
        const field = prev === "."; // s.end, obj.case: a field, not a keyword
        c = field ? "" : KEYWORDS.has(id) ? "kw" : CONSTANTS.has(id) ? "const" : functions.has(id) ? "fn" : "";
      } else if (sstr) {
        if (/[\w)\]}'.]$/.test(prev) && !KEYWORDS.has(prev)) {
          // a transpose: one quote, then go on after it
          out.push({ from, to: from + 1, c: "op" });
          prev = "'";
          re.lastIndex = from + 1;
          continue;
        }
        c = "str";
      } else if (br) c = "br";
      else if (op) c = "op";
      out.push({ from, to: from + tok.length, c });
      if (!/^\s+$/.test(tok)) prev = tok;
    }
    // the name a `function` line defines: after its `=`, or right after `function`
    out.forEach((t, i) => {
      if (t.c !== "kw" || src.slice(t.from, t.to) !== "function") return;
      let k = i + 1;
      const eol = (j) => j >= out.length || src.slice(out[j].from, out[j].to).includes("\n");
      let eq = -1;
      for (let j = k; !eol(j) && src[out[j].from] !== "("; j++) if (src.slice(out[j].from, out[j].to) === "=") { eq = j; break; }
      if (eq >= 0) k = eq + 1;
      while (!eol(k) && /^\s+$/.test(src.slice(out[k].from, out[k].to))) k++;
      if (!eol(k) && /^[A-Za-z_]/.test(src[out[k].from]) && out[k].c !== "kw") out[k].c = "fn";
    });
    return out;
  }

  function tokensC(src) {
    const re = /(\/\*[\s\S]*?(?:\*\/|(?![\s\S]))|\/\/[^\n]*)|(^[ \t]*#[^\n]*)|("(?:[^"\\\n]|\\.)*"?|'(?:[^'\\\n]|\\.)*'?)|((?:\b0[xX][\da-fA-F]+|\b\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?[uUlLfF]*)|([A-Za-z_]\w*)|([()[\]{}])|([\s\S])/gm;
    const out = [];
    for (const m of src.matchAll(re)) {
      const [tok, com, pre, str, num, id, br] = m;
      const c = com ? "com" : pre ? "kw" : str ? "str" : num ? "num" : id ? (C_KEYWORDS.has(id) ? "kw" : "") : br ? "br" : "";
      out.push({ from: m.index, to: m.index + tok.length, c });
    }
    return out;
  }

  // ------------------------------------------------------------ drawing
  // The text as one <div class="ln"> per line (the line numbers are CSS counters on them),
  // with the token classes and the marks: [{ from, to, cls }] such as a matching bracket or
  // a find result.
  function render(src, toks, marks = []) {
    const cuts = new Set([0, src.length]);
    for (const t of toks) { cuts.add(t.from); cuts.add(t.to); }
    for (const m of marks) { cuts.add(m.from); cuts.add(m.to); }
    for (let i = src.indexOf("\n"); i >= 0; i = src.indexOf("\n", i + 1)) { cuts.add(i); cuts.add(i + 1); }
    const at = [...cuts].filter((x) => x >= 0 && x <= src.length).sort((a, b) => a - b);
    let html = "";
    let line = "";
    let ti = 0;
    const endLine = () => { html += `<div class="ln">${line || "<br>"}</div>`; line = ""; };
    for (let k = 0; k + 1 < at.length; k++) {
      const a = at[k], b = at[k + 1];
      const text = src.slice(a, b);
      if (text === "\n") { endLine(); continue; }
      while (ti < toks.length && toks[ti].to <= a) ti++;
      const tc = ti < toks.length && toks[ti].from <= a ? toks[ti].c : "";
      const cls = [];
      if (tc) cls.push("tok-" + tc);
      for (const m of marks) if (m.from <= a && m.to >= b) cls.push(m.cls);
      line += cls.length ? `<span class="${cls.join(" ")}">${escHtml(text)}</span>` : escHtml(text);
    }
    endLine();
    return html;
  }

  // ------------------------------------------------------------ structure
  const OPENERS = new Set(["if", "for", "parfor", "while", "do", "switch", "try", "function", "unwind_protect", "classdef", "properties", "methods", "events", "enumeration"]);
  const MIDDLES = new Set(["else", "elseif", "case", "otherwise", "catch", "unwind_protect_cleanup"]);
  const CLOSERS = new Set(["end", "until", "endif", "endfor", "endwhile", "endfunction", "endswitch", "end_try_catch", "end_unwind_protect"]);

  // The block keywords outside brackets ({ from, to, word }), with each opener's group: the
  // opener, its middles (else, case…) and its end. `end` inside an index (x(end)) is left out.
  function blocks(src, toks) {
    const kws = [];
    let depth = 0;
    for (const t of toks) {
      if (t.c === "br") depth = Math.max(0, depth + ("([{".includes(src[t.from]) ? 1 : -1));
      else if (t.c === "kw" && depth === 0) {
        const word = src.slice(t.from, t.to);
        if (OPENERS.has(word) || MIDDLES.has(word) || CLOSERS.has(word)) kws.push({ from: t.from, to: t.to, word });
      }
    }
    const stack = [];
    for (const k of kws) {
      if (OPENERS.has(k.word)) { k.group = [k]; stack.push(k); }
      else if (MIDDLES.has(k.word)) { const o = stack[stack.length - 1]; if (o) { k.group = o.group; k.opener = o; o.group.push(k); } }
      else { const o = stack.pop(); if (o) { k.group = o.group; k.opener = o; o.group.push(k); } }
    }
    return kws;
  }

  // Marks for the cursor at `pos`: the bracket next to it and its partner (or the bracket
  // alone, as an error, when it has none), else the block keyword under it and its group.
  function cursorMarks(src, toks, pos) {
    const brs = toks.filter((t) => t.c === "br");
    const here = brs.find((t) => t.from === pos - 1 && ")]}".includes(src[t.from])) || brs.find((t) => t.from === pos && "([{".includes(src[t.from])) ||
      brs.find((t) => t.from === pos - 1) || brs.find((t) => t.from === pos);
    if (here) {
      const i = brs.indexOf(here);
      const open = "([{".includes(src[here.from]);
      const pair = { "(": ")", "[": "]", "{": "}", ")": "(", "]": "[", "}": "{" };
      let depth = 0;
      for (let k = i; open ? k < brs.length : k >= 0; k += open ? 1 : -1) {
        const ch = src[brs[k].from];
        depth += ("([{".includes(ch) ? 1 : -1) * (open ? 1 : -1);
        if (depth === 0) {
          const ok = ch === pair[src[here.from]];
          const cls = ok ? "br-match" : "br-bad";
          return [{ from: here.from, to: here.to, cls }, { from: brs[k].from, to: brs[k].to, cls }];
        }
      }
      return [{ from: here.from, to: here.to, cls: "br-bad" }];
    }
    const kw = blocks(src, toks).find((k) => k.from <= pos && pos <= k.to);
    if (kw?.group?.length > 1) return kw.group.map((k) => ({ from: k.from, to: k.to, cls: "kw-match" }));
    return [];
  }

  // ------------------------------------------------------------ editing
  /** Replace [from, to) by `text` as one undoable edit, and leave the cursor after it. */
  function insert(ta, text, from = ta.selectionStart, to = ta.selectionEnd) {
    if (document.activeElement !== ta) ta.focus({ preventScroll: true });
    ta.setSelectionRange(from, to);
    const ok = text ? document.execCommand("insertText", false, text) : from === to || document.execCommand("delete");
    if (!ok) {
      // no execCommand: still edit, without the undo step
      ta.setRangeText(text, from, to, "end");
      ta.dispatchEvent(new Event("input", { bubbles: true }));
    }
  }

  const lineStart = (s, i) => s.lastIndexOf("\n", i - 1) + 1;
  const lineEnd = (s, i) => { const e = s.indexOf("\n", i); return e < 0 ? s.length : e; };
  const indentOf = (line) => line.match(/^[ \t]*/)[0];

  /** The indent step the text already uses: a tab, 4 spaces or (by default) 2. */
  function unitOf(src) {
    let min = 0;
    for (const l of src.split("\n")) {
      const ind = indentOf(l);
      if (!ind || ind.length === l.length) continue;
      if (ind[0] === "\t") return "\t";
      if (!min || ind.length < min) min = ind.length;
    }
    return min === 4 || min === 3 || min === 8 ? " ".repeat(Math.min(min, 4)) : "  ";
  }

  /** The selected lines: [start of the first, end of the last]. */
  function lineRange(ta) {
    const s = ta.value;
    let a = ta.selectionStart, b = ta.selectionEnd;
    if (b > a && s[b - 1] === "\n") b--; // a selection ending at a line start leaves that line out
    return [lineStart(s, a), lineEnd(s, b)];
  }

  /** Replace the selected lines by `fn(lines)`, keeping them selected. */
  function editLines(ta, fn) {
    const [a, b] = lineRange(ta);
    const text = fn(ta.value.slice(a, b).split("\n")).join("\n");
    const collapsed = ta.selectionStart === ta.selectionEnd;
    const caret = ta.selectionStart - a;
    const before = ta.value.slice(a, b);
    insert(ta, text, a, b);
    if (collapsed && !before.includes("\n")) {
      // one line: the cursor stays on the same text
      const shift = text.length - before.length;
      const p = Math.max(a, Math.min(a + text.length, a + caret + (caret >= indentOf(before).length ? shift : 0)));
      ta.setSelectionRange(p, p);
    } else ta.setSelectionRange(a, a + text.length);
  }

  function commentToggle(ta, lang) {
    const mark = lang === "c" ? "//" : "%";
    editLines(ta, (lines) => {
      const code = lines.filter((l) => l.trim());
      const all = code.length > 0 && code.every((l) => l.trimStart().startsWith(mark));
      if (all) return lines.map((l) => l.replace(new RegExp(`^([ \\t]*)${mark === "%" ? "%" : "\\/\\/"} ?`), "$1"));
      // the comment marks line up at the smallest indent
      const ind = Math.min(...code.map((l) => indentOf(l).length), Infinity);
      return lines.map((l) => (l.trim() ? l.slice(0, ind) + mark + " " + l.slice(ind) : l));
    });
  }

  function indentLines(ta, out) {
    const unit = unitOf(ta.value);
    editLines(ta, (lines) =>
      lines.map((l) => {
        if (!out) return l.trim() ? unit + l : l;
        if (l.startsWith("\t")) return l.slice(1);
        const n = Math.min(indentOf(l).replace(/\t/g, "").length, unit === "\t" ? 2 : unit.length);
        return l.slice(n);
      }),
    );
  }

  // The indent a line starting with closing or middle keyword `kw` should have: its opener's
  // (`case` and `otherwise` one step inside their `switch`).
  function closingIndent(src, kw) {
    if (!kw.opener) return null;
    const o = kw.opener;
    const ind = indentOf(src.slice(lineStart(src, o.from)));
    if (o.word === "switch" && (kw.word === "case" || kw.word === "otherwise")) return ind + unitOf(src);
    return ind;
  }

  /** Enter: a new line with the indent of this one, one step more after an opening line. */
  function newline(ta, toks) {
    const s = ta.value;
    const pos = ta.selectionStart;
    const ls = lineStart(s, pos);
    const kws = blocks(s, toks).filter((k) => k.from >= ls && k.to <= pos);
    let net = 0;
    kws.forEach((k, i) => {
      if (OPENERS.has(k.word)) net++;
      else if (CLOSERS.has(k.word)) net--;
      else if (i === 0) net++; // else, case…: the lines after it go one step in
    });
    let ind = indentOf(s.slice(ls, pos));
    if (net > 0) ind += unitOf(s);
    else if (net < 0 && kws[0] && !CLOSERS.has(kws[0].word)) ind = ind.slice(0, Math.max(0, ind.length - unitOf(s).length));
    // the white space after the cursor goes, so the new line starts at its indent
    const rest = s.slice(pos, lineEnd(s, pos)).match(/^[ \t]*/)[0].length;
    insert(ta, "\n" + ind, pos, Math.max(ta.selectionEnd, pos + rest));
  }

  /** After typing: a line that is now just `end`, `else`, `case …`… moves to its opener's indent. */
  function dedent(ta, toks) {
    const s = ta.value;
    const pos = ta.selectionStart;
    if (pos !== ta.selectionEnd) return false;
    const ls = lineStart(s, pos);
    const line = s.slice(ls, lineEnd(s, pos));
    const word = line.trim().match(/^[a-z_]+/)?.[0];
    if (!word || !(CLOSERS.has(word) || MIDDLES.has(word)) || pos - ls !== indentOf(line).length + word.length) return false;
    const kw = blocks(s, toks).find((k) => k.from === ls + indentOf(line).length);
    if (!kw) return false;
    const want = closingIndent(s, kw);
    const have = indentOf(line);
    if (want == null || want === have) return false;
    insert(ta, want, ls, ls + have.length);
    const p = ls + want.length + word.length;
    ta.setSelectionRange(p, p);
    return true;
  }

  /**
   * The editing keys of a code editor. `lang`: "numera", "c" or "text" (text cells: only
   * Tab and the line keys). Returns true if it handled the key.
   */
  function onKey(e, ta, lang, toks) {
    const mod = /mac/i.test(navigator.platform) ? e.metaKey : e.ctrlKey;
    const code = lang !== "text";
    if (e.key === "Enter" && !e.shiftKey && !e.altKey && !e.ctrlKey && !e.metaKey && code) {
      e.preventDefault();
      newline(ta, toks());
      return true;
    }
    if (e.key === "Tab" && !mod && !e.altKey) {
      e.preventDefault();
      const multi = ta.value.slice(ta.selectionStart, ta.selectionEnd).includes("\n");
      if (e.shiftKey || multi) indentLines(ta, e.shiftKey);
      else {
        const unit = unitOf(ta.value);
        const col = ta.selectionStart - lineStart(ta.value, ta.selectionStart);
        insert(ta, unit === "\t" ? "\t" : " ".repeat(unit.length - (col % unit.length)));
      }
      return true;
    }
    if (mod && !e.altKey && (e.key === "/" || e.code === "Slash") && code) {
      e.preventDefault();
      commentToggle(ta, lang);
      return true;
    }
    if (mod && !e.altKey && !e.shiftKey && (e.key === "]" || e.key === "[")) {
      e.preventDefault();
      indentLines(ta, e.key === "[");
      return true;
    }
    if (e.key === "Backspace" && !mod && !e.altKey && code && ta.selectionStart === ta.selectionEnd) {
      // in the indent, Backspace goes back one indent step
      const s = ta.value, pos = ta.selectionStart, ls = lineStart(s, pos);
      const before = s.slice(ls, pos);
      const unit = unitOf(s);
      if (before.length >= 2 && /^ +$/.test(before) && unit !== "\t") {
        e.preventDefault();
        const n = before.length % unit.length || unit.length;
        insert(ta, "", pos - n, pos);
        return true;
      }
    }
    return false;
  }

  // ------------------------------------------------------------ find and replace
  /**
   * The find bar. `host.sources()` lists the textareas to search, in order; `host.reveal(ta)`
   * makes one visible (opens a text cell's editor, scrolls to it); `host.redraw(ta)` draws its
   * marks again.
   */
  function findBar(el, host) {
    const q = el.querySelector(".find-text");
    const r = el.querySelector(".find-replace");
    const count = el.querySelector(".find-count");
    const opt = { case: false, regex: false, word: false };
    let cur = null; // { ta, from, to }

    function pattern() {
      if (!q.value) return null;
      let src = opt.regex ? q.value : q.value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
      if (opt.word) src = `\\b(?:${src})\\b`;
      try {
        return new RegExp(src, opt.case ? "g" : "gi");
      } catch {
        return null;
      }
    }
    function matches(ta) {
      const re = pattern();
      if (!re || el.hidden) return [];
      const out = [];
      for (const m of ta.value.matchAll(re)) {
        if (!m[0].length) continue;
        out.push({ from: m.index, to: m.index + m[0].length });
        if (out.length > 5000) break;
      }
      return out;
    }
    function all() {
      return host.sources().flatMap((ta) => matches(ta).map((m) => ({ ta, ...m })));
    }
    function redrawAll() {
      for (const ta of host.sources()) host.redraw(ta);
    }
    function status() {
      const list = all();
      const i = cur ? list.findIndex((m) => m.ta === cur.ta && m.from === cur.from) : -1;
      el.classList.toggle("none", !!q.value && list.length === 0);
      count.textContent = !q.value ? "" : list.length === 0 ? (pattern() ? "No results" : "Bad pattern") : i >= 0 ? `${i + 1} of ${list.length}` : `${list.length} found`;
      return list;
    }
    function go(step) {
      const list = all();
      if (!list.length) { cur = null; redrawAll(); status(); return; }
      const tas = host.sources();
      // from the current match, or from the cursor in the focused source
      const ref = cur && tas.includes(cur.ta) ? cur : (() => {
        const ta = tas.includes(document.activeElement) ? document.activeElement : tas.includes(lastTa) ? lastTa : tas[0];
        return { ta, from: step > 0 ? ta.selectionStart - 1 : ta.selectionStart, to: ta.selectionStart };
      })();
      const key = (m) => tas.indexOf(m.ta) * 1e9 + m.from;
      const k = key(ref);
      let next = step > 0 ? list.find((m) => key(m) > k) || list[0] : [...list].reverse().find((m) => key(m) < k) || list[list.length - 1];
      cur = next;
      host.reveal(next.ta);
      next.ta.setSelectionRange(next.from, next.to);
      redrawAll();
      const lines = next.ta.value.slice(0, next.from).split("\n").length - 1;
      next.ta.parentElement.querySelector(".highlight")?.children[lines]?.scrollIntoView({ block: "nearest" });
      status();
    }
    function replaceOne() {
      if (!cur || !matches(cur.ta).some((m) => m.from === cur.from && m.to === cur.to)) return go(1);
      const { ta, from, to } = cur;
      const re = pattern();
      const text = ta.value.slice(from, to);
      const by = opt.regex ? text.replace(new RegExp(re.source, re.flags.replace("g", "")), r.value) : r.value;
      insert(ta, by, from, to);
      cur = { ta, from: from + by.length - 1, to: from + by.length };
      r.focus();
      go(1);
    }
    function replaceAll() {
      const re = pattern();
      if (!re) return;
      let n = 0;
      for (const ta of host.sources()) {
        const found = matches(ta).length;
        if (!found) continue;
        const text = ta.value.replace(re, opt.regex ? r.value : () => r.value);
        n += found;
        insert(ta, text, 0, ta.value.length); // one undo step per cell
      }
      cur = null;
      r.focus();
      redrawAll();
      status();
      count.textContent = `Replaced ${n}`;
    }
    let lastTa = null;
    document.addEventListener("focusin", (e) => { if (e.target.matches?.("textarea.source")) lastTa = e.target; });

    function open(replace) {
      const was = el.hidden;
      el.hidden = false;
      el.classList.toggle("replacing", !!replace);
      const ta = document.activeElement?.matches?.("textarea.source") ? document.activeElement : null;
      const sel = ta ? ta.value.slice(ta.selectionStart, ta.selectionEnd) : "";
      if (sel && !sel.includes("\n")) q.value = sel;
      (replace && q.value ? r : q).focus();
      q.select();
      if (was || sel) { cur = null; redrawAll(); }
      status();
    }
    function close() {
      if (el.hidden) return;
      el.hidden = true;
      const c = cur;
      cur = null;
      redrawAll();
      if (c && host.sources().includes(c.ta)) {
        c.ta.focus();
        c.ta.setSelectionRange(c.from, c.to);
      }
    }
    q.addEventListener("input", () => { cur = null; redrawAll(); status(); });
    q.addEventListener("keydown", (e) => {
      if (e.key === "Enter") { e.preventDefault(); go(e.shiftKey ? -1 : 1); }
      else if (e.key === "Escape") { e.preventDefault(); close(); }
    });
    r.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) { e.preventDefault(); replaceAll(); }
      else if (e.key === "Enter") { e.preventDefault(); replaceOne(); }
      else if (e.key === "Escape") { e.preventDefault(); close(); }
    });
    el.addEventListener("click", (e) => {
      const b = e.target.closest("button");
      if (!b) return;
      const a = b.dataset.find;
      if (a in opt) {
        opt[a] = !opt[a];
        b.setAttribute("aria-pressed", opt[a]);
        cur = null;
        redrawAll();
        status();
        q.focus();
      } else if (a === "next" || a === "prev") go(a === "next" ? 1 : -1);
      else if (a === "replace") replaceOne();
      else if (a === "all") replaceAll();
      else if (a === "toggle") open(!el.classList.contains("replacing"));
      else if (a === "close") close();
    });
    return {
      open,
      close,
      get visible() { return !el.hidden; },
      /** Marks for one source: every match, and the current one. */
      marks(ta) {
        if (el.hidden || !q.value) return [];
        return matches(ta).map((m) => ({ ...m, cls: cur && cur.ta === ta && cur.from === m.from ? "find-cur" : "find-hit" }));
      },
      /** The sources changed (cells added, typed in): recount. */
      refresh() { if (!el.hidden) status(); },
    };
  }

  return { tokens, render, blocks, cursorMarks, insert, onKey, dedent, commentToggle, indentLines, unitOf, findBar };
})();
