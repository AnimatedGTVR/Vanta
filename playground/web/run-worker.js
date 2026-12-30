// Compiles the C that Vanta generates and runs it, in a Web Worker so a long
// or endless program never freezes the page (the page stops it by ending the
// worker).
//
// The C compiler is wcc from xcc (https://github.com/tyfkda/xcc, MIT), built
// as WebAssembly: cc.wasm. It reads its headers and libraries from an
// in-memory /usr (wcc-files.json), and links in the Vanta runtime, compiled
// ahead of time (/usr/lib/vanta_rt.o).
//
// Messages in:  {type: "run", c: "...", stdin: "..."}
// Messages out: {type: "status", text}            progress
//               {type: "compile-error", text}     wcc rejected the C
//               {type: "output", text, isError}   the program's output
//               {type: "exit", code, ms}          the program finished
//               {type: "crash", text}             it trapped (e.g. ran out of stack)
importScripts("vanta-run.js");

const STACK_SIZE = 8 * 1024 * 1024; // the same as a native thread
const OUTPUT_LIMIT = 1 << 20;       // stop a program after 1 MiB of output

let ready = null;

function setUp() {
    if (!ready) {
        ready = (async () => {
            postMessage({ type: "status", text: "Downloading the C compiler…" });
            const [cc, files] = await Promise.all([
                WebAssembly.compileStreaming(fetch("wcc/cc.wasm")),
                fetch("wcc/wcc-files.json").then((r) => r.json()),
            ]);
            const fs = new VantaRun.MemoryFs();
            fs.mkdirs("/tmp");
            for (const [path, b64] of Object.entries(files)) {
                fs.writeFile(path, Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)));
            }
            return { cc, fs };
        })();
        ready.catch(() => { ready = null; });
    }
    return ready;
}

class OutputLimit extends Error {}

onmessage = async (ev) => {
    const msg = ev.data;
    if (msg.type !== "run") return;
    let env;
    try {
        env = await setUp();
    } catch (e) {
        postMessage({ type: "crash", text: "Could not load the C compiler: " + e.message });
        return;
    }

    // 1. C to WebAssembly.
    postMessage({ type: "status", text: "Compiling…" });
    const { cc, fs } = env;
    fs.writeFile("/tmp/main.c", msg.c);
    fs.remove("/tmp/main.wasm");
    let ccErrors = "";
    const ccCode = VantaRun.run(cc, {
        fs,
        args: ["--stack-size=" + STACK_SIZE, "-o", "/tmp/main.wasm", "/tmp/main.c", "/usr/lib/vanta_rt.o"],
        onOutput: (text) => { ccErrors += text; },
    });
    const wasm = fs.readFile("/tmp/main.wasm");
    if (ccCode !== 0 || !wasm) {
        postMessage({ type: "compile-error", text: ccErrors });
        return;
    }

    // 2. Run it, sending output in batches.
    postMessage({ type: "status", text: "Running…" });
    let pending = "", pendingErr = "", total = 0, lastFlush = performance.now();
    const flush = () => {
        if (pending) postMessage({ type: "output", text: pending, isError: false });
        if (pendingErr) postMessage({ type: "output", text: pendingErr, isError: true });
        pending = pendingErr = "";
        lastFlush = performance.now();
    };
    const started = performance.now();
    try {
        const module = await WebAssembly.compile(wasm);
        const code = VantaRun.run(module, {
            stdin: msg.stdin || "",
            onOutput: (text, isError) => {
                total += text.length;
                if (isError) pendingErr += text; else pending += text;
                if (total > OUTPUT_LIMIT) throw new OutputLimit();
                if (pending.length + pendingErr.length > 8192 || performance.now() - lastFlush > 50) flush();
            },
        });
        flush();
        postMessage({ type: "exit", code, ms: performance.now() - started });
    } catch (e) {
        flush();
        if (e instanceof OutputLimit) {
            postMessage({ type: "crash", text: "Stopped: the program printed more than 1 MB." });
        } else if (e instanceof WebAssembly.RuntimeError) {
            const hint = /memory access out of bounds|call stack/.test(e.message)
                ? " This usually means the program ran out of stack (very deep recursion or a huge local array)."
                : "";
            postMessage({ type: "crash", text: "The program crashed: " + e.message + "." + hint });
        } else {
            postMessage({ type: "crash", text: "The program crashed: " + (e && e.message ? e.message : String(e)) });
        }
    }
};
