// The Vanta playground: an editor that checks code with the Vanta compiler,
// built to WebAssembly (vanta_playground.wasm, see playground/src/lib.rs).
(function () {
    "use strict";

    const $ = (id) => document.getElementById(id);
    const source = $("source");
    const highlight = $("highlight").firstElementChild;
    const gutter = $("gutter");
    const statusEl = $("status");
    const problemsEl = $("problems");
    const outputEl = $("output");

    // ----- the compiler ---------------------------------------------------------

    let wasm = null;
    let wasmBytes = null;

    async function loadCompiler() {
        const response = await fetch("vanta_playground.wasm");
        if (!response.ok) {
            throw new Error("could not download the compiler (" + response.status + ")");
        }
        wasmBytes = await response.arrayBuffer();
        await instantiate();
    }

    async function instantiate() {
        const { instance } = await WebAssembly.instantiate(wasmBytes, {});
        wasm = instance.exports;
    }

    // Actions: 0 check, 1 check and generate C, 2 format.
    function compile(code, action) {
        const data = new TextEncoder().encode(code);
        const ptr = wasm.alloc(data.length);
        new Uint8Array(wasm.memory.buffer, ptr, data.length).set(data);
        try {
            wasm.run(ptr, data.length, action);
        } catch (e) {
            // A compiler crash leaves the module unusable: start a fresh one.
            instantiate();
            return { ok: false, crashed: true, output: "The compiler crashed on this program (" + e.message + ").\nPlease report it: https://github.com/AnimatedGTVR/Vanta/issues", diagnostics: [] };
        }
        const out = new Uint8Array(wasm.memory.buffer, wasm.result_ptr(), wasm.result_len());
        return JSON.parse(new TextDecoder().decode(out));
    }

    // ----- the editor -------------------------------------------------------------

    function escapeHtml(s) {
        return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    }

    let marks = new Map(); // line -> "err" | "warn"

    function render() {
        const code = source.value;
        let html;
        if (typeof hljs !== "undefined" && hljs.getLanguage && hljs.getLanguage("vanta")) {
            html = hljs.highlight("vanta", code, true).value;
        } else {
            html = escapeHtml(code);
        }
        // A trailing newline needs a character after it to take up a line.
        highlight.innerHTML = html + "\n ";

        const lines = code.split("\n").length;
        let g = "";
        for (let i = 1; i <= lines; i++) {
            const m = marks.get(i);
            g += m ? `<div class="${m}">${i}</div>` : `<div>${i}</div>`;
        }
        gutter.innerHTML = g;

        // Grow the textarea to its content; the editor box scrolls.
        source.style.height = "auto";
        source.style.height = source.scrollHeight + "px";
        source.style.width = "auto";
        source.style.width = Math.max(source.parentElement.clientWidth, source.scrollWidth) + "px";
    }

    function lineStart(text, pos) {
        return text.lastIndexOf("\n", pos - 1) + 1;
    }

    function insert(text) {
        // execCommand keeps the browser's undo history working.
        if (!document.execCommand("insertText", false, text)) {
            source.setRangeText(text, source.selectionStart, source.selectionEnd, "end");
        }
        onEdit();
    }

    source.addEventListener("keydown", (e) => {
        const v = source.value;
        if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
            e.preventDefault();
            runProgram();
            return;
        }
        if (e.key === "F" && e.shiftKey && e.altKey) {
            e.preventDefault();
            format();
            return;
        }
        if (e.key === "Tab" && !e.shiftKey && source.selectionStart === source.selectionEnd) {
            e.preventDefault();
            insert("    ");
            return;
        }
        if (e.key === "Enter" && !e.shiftKey) {
            // Keep the indentation; indent once more after an opening `[`.
            e.preventDefault();
            const start = lineStart(v, source.selectionStart);
            const line = v.slice(start, source.selectionStart);
            let indent = line.match(/^\s*/)[0];
            if (/\[\s*(\/\/.*)?$/.test(line)) {
                indent += "    ";
            }
            insert("\n" + indent);
            return;
        }
        if (e.key === "]") {
            // Typing `]` on a line of spaces moves it back one level.
            const start = lineStart(v, source.selectionStart);
            const before = v.slice(start, source.selectionStart);
            if (/^ {4,}$/.test(before) && source.selectionStart === source.selectionEnd) {
                e.preventDefault();
                source.setSelectionRange(source.selectionStart - 4, source.selectionStart);
                insert("]");
            }
        }
    });

    let timer = null;
    function onEdit() {
        render();
        try {
            localStorage.setItem("vanta-playground", source.value);
        } catch (e) { /* private browsing */ }
        clearTimeout(timer);
        timer = setTimeout(() => check(false), 350);
    }
    source.addEventListener("input", onEdit);
    window.addEventListener("resize", render);

    function goTo(line, column) {
        const lines = source.value.split("\n");
        let pos = 0;
        for (let i = 0; i < line - 1 && i < lines.length; i++) {
            pos += lines[i].length + 1;
        }
        const end = pos + (lines[line - 1] || "").length;
        pos = Math.min(pos + column - 1, end);
        source.focus();
        source.setSelectionRange(pos, end);
        // Scroll the line into view.
        const lineHeight = parseFloat(getComputedStyle(source).lineHeight);
        const editor = $("editor");
        const y = (line - 1) * lineHeight;
        if (y < editor.scrollTop || y > editor.scrollTop + editor.clientHeight - 3 * lineHeight) {
            editor.scrollTop = Math.max(0, y - editor.clientHeight / 3);
        }
    }

    // ----- actions --------------------------------------------------------------

    let showingC = false;

    function check(fromUser) {
        if (!wasm || running) {
            return null;
        }
        const result = compile(source.value, showingC ? 1 : 0);
        marks = new Map();
        problemsEl.innerHTML = "";
        for (const d of result.diagnostics) {
            const kind = d.severity === "error" ? "err" : "warn";
            if (marks.get(d.line) !== "err") {
                marks.set(d.line, kind);
            }
            const li = document.createElement("li");
            li.className = d.severity;
            li.innerHTML = `<span class="where">${d.line}:${d.column}</span><span class="sev">${d.severity}[${d.code}]</span> ${escapeHtml(d.message)}`;
            li.addEventListener("click", () => goTo(d.line, d.column));
            problemsEl.appendChild(li);
        }
        render();

        const errors = result.diagnostics.filter((d) => d.severity === "error").length;
        const warnings = result.diagnostics.length - errors;
        if (result.crashed) {
            setStatus("bad", "Internal compiler error");
        } else if (result.ok && warnings === 0) {
            setStatus("ok", "✓ No problems: this program compiles.");
        } else if (result.ok) {
            setStatus("ok", `✓ Compiles, with ${plural(warnings, "warning")}.`);
        } else if (errors === 0) {
            setStatus("bad", "This program does not compile.");
        } else {
            setStatus("bad", `${plural(errors, "error")}${warnings ? ", " + plural(warnings, "warning") : ""}`);
        }

        if (showingC && result.ok) {
            outputEl.textContent = result.output + result.c;
        } else if (result.output.trim() || !hasRunOutput) {
            outputEl.textContent = result.output.trim() ? result.output : (result.ok ? "Press Run (Ctrl+Enter) to run it." : "");
            hasRunOutput = false;
        }
        return result;
    }

    // ----- running -------------------------------------------------------------

    const RUN_TIME_LIMIT = 30000;
    let worker = null;
    let running = false;
    let hasRunOutput = false;
    let runTimer = null;

    function append(text, cls) {
        const span = document.createElement("span");
        if (cls) span.className = cls;
        span.textContent = text;
        outputEl.appendChild(span);
        outputEl.scrollTop = outputEl.scrollHeight;
    }

    function setRunning(on) {
        running = on;
        $("run").hidden = on;
        $("stop").hidden = !on;
        clearTimeout(runTimer);
        if (on) {
            runTimer = setTimeout(() => stop("Stopped after " + RUN_TIME_LIMIT / 1000 + " seconds."), RUN_TIME_LIMIT);
        }
    }

    function stop(reason) {
        if (worker) {
            worker.terminate();
            worker = null; // a fresh one next time (it keeps the compiler in memory otherwise)
        }
        if (running) {
            append("\n" + reason + "\n", "note");
            setStatus("bad", reason);
            setRunning(false);
        }
    }

    function runProgram() {
        if (!wasm || running) return;
        const wasShowingC = showingC;
        showingC = true; // ask the compiler for C as well
        const result = check(true);
        showingC = wasShowingC;
        if (!result || !result.ok) {
            return; // the errors are shown
        }
        outputEl.textContent = "";
        if (result.output.trim()) append(result.output + "\n", "note");
        hasRunOutput = true;
        if (!worker) {
            worker = new Worker("run-worker.js");
            worker.onmessage = onWorkerMessage;
            worker.onerror = (e) => {
                e.preventDefault();
                onWorkerMessage({ data: { type: "crash", text: "The runner failed: " + (e.message || "unknown error") } });
                worker = null;
            };
        }
        setRunning(true);
        worker.postMessage({ type: "run", c: result.c, stdin: $("stdin").value });
    }

    function onWorkerMessage(ev) {
        const m = ev.data;
        switch (m.type) {
        case "status":
            setStatus("", m.text);
            break;
        case "output":
            append(m.text, m.isError ? "err" : "");
            break;
        case "exit":
            setRunning(false);
            if (m.code === 0) {
                setStatus("ok", `✓ Finished in ${formatMs(m.ms)}.`);
            } else {
                setStatus("bad", `Finished with exit code ${m.code} (${formatMs(m.ms)}).`);
            }
            if (!outputEl.textContent) append("(no output)", "note");
            break;
        case "crash":
            setRunning(false);
            setStatus("bad", "The program stopped.");
            append("\n" + m.text + "\n", "err");
            break;
        case "compile-error":
            setRunning(false);
            setStatus("bad", "The playground could not run this program.");
            append(explainCompileError(m.text), "err");
            break;
        }
    }

    function formatMs(ms) {
        return ms < 1000 ? Math.max(1, Math.round(ms)) + " ms" : (ms / 1000).toFixed(2) + " s";
    }

    // wcc, the browser's C compiler, is smaller than GCC; explain its known limits.
    function explainCompileError(text) {
        if (/only escape goto supported/.test(text)) {
            return "The playground's C compiler cannot handle `break` or `continue` inside a " +
                "`match` or `ask` that produces a value. Use a `when` statement for the " +
                "`break`/`continue` instead, or run the program with the installed Vanta.\n";
        }
        return "Vanta checked this program, but the playground's C compiler could not compile " +
            "the generated C. Please report it: https://github.com/AnimatedGTVR/Vanta/issues\n\n" + text;
    }

    function plural(n, word) {
        return n + " " + word + (n === 1 ? "" : "s");
    }

    function setStatus(kind, text) {
        statusEl.className = "status " + kind;
        statusEl.textContent = text;
    }

    function format() {
        if (!wasm) {
            return;
        }
        const result = compile(source.value, 2);
        if (!result.ok) {
            setStatus("bad", "Cannot format: fix the syntax errors first.");
            return;
        }
        if (result.output !== source.value) {
            source.focus();
            source.select();
            insert(result.output);
        }
    }

    $("run").addEventListener("click", runProgram);
    $("stop").addEventListener("click", () => stop("Stopped."));
    $("format").addEventListener("click", format);
    $("show-c").addEventListener("click", () => {
        if (running) return;
        showingC = !showingC;
        $("show-c").textContent = showingC ? "Hide C" : "Show C";
        hasRunOutput = false;
        check(true);
    });

    // ----- examples and sharing ---------------------------------------------------

    const select = $("examples");
    VANTA_EXAMPLES.forEach((ex, i) => {
        const o = document.createElement("option");
        o.value = String(i);
        o.textContent = ex.name;
        select.appendChild(o);
    });
    const custom = document.createElement("option");
    custom.value = "";
    custom.textContent = "(your code)";
    select.appendChild(custom);
    select.addEventListener("change", () => {
        if (select.value === "") {
            return;
        }
        source.value = VANTA_EXAMPLES[Number(select.value)].code;
        history.replaceState(null, "", location.pathname);
        hasRunOutput = false;
        onEdit();
        check(true);
    });
    source.addEventListener("input", () => { select.value = ""; });

    function encode(text) {
        const bytes = new TextEncoder().encode(text);
        let s = "";
        bytes.forEach((b) => { s += String.fromCharCode(b); });
        return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
    }

    function decode(b64) {
        const s = atob(b64.replace(/-/g, "+").replace(/_/g, "/"));
        return new TextDecoder().decode(Uint8Array.from(s, (c) => c.charCodeAt(0)));
    }

    $("share").addEventListener("click", async () => {
        const url = location.origin + location.pathname + "#code=" + encode(source.value);
        history.replaceState(null, "", url);
        try {
            await navigator.clipboard.writeText(url);
            setStatus("ok", "Link copied: anyone who opens it sees this code.");
        } catch (e) {
            setStatus("ok", "Copy the address bar to share this code.");
        }
    });

    function initialCode() {
        const m = location.hash.match(/^#code=(.+)$/);
        if (m) {
            try {
                select.value = "";
                return decode(m[1]);
            } catch (e) { /* a broken link: fall through */ }
        }
        try {
            const saved = localStorage.getItem("vanta-playground");
            if (saved) {
                select.value = "";
                return saved;
            }
        } catch (e) { /* private browsing */ }
        select.value = "0";
        return VANTA_EXAMPLES[0].code;
    }

    source.value = initialCode();
    render();
    loadCompiler().then(() => check(false)).catch((e) => setStatus("bad", "Could not load the compiler: " + e.message));
})();
