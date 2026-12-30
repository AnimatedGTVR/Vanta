// Runs the golden programs (tests/compiler/run), and the examples in the
// playground's menu, through the browser
// playground's pipeline, in Node: the Vanta compiler built to WebAssembly,
// then the C compiler cc.wasm (wcc), then the program, with the page's own
// runtime (playground/web/vanta-run.js). Compares output and exit codes.
//
// Usage: node scripts/test_playground.mjs   (after scripts/build_site.sh)
import { readFileSync, readdirSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";

const root = new URL("..", import.meta.url).pathname;
const site = join(root, "target/book/playground");
const VantaRun = createRequire(import.meta.url)(join(root, "playground/web/vanta-run.js"));

const vanta = new WebAssembly.Instance(new WebAssembly.Module(readFileSync(join(site, "vanta_playground.wasm"))), {}).exports;
const cc = new WebAssembly.Module(readFileSync(join(site, "wcc/cc.wasm")));
const files = JSON.parse(readFileSync(join(site, "wcc/wcc-files.json"), "utf8"));

function toC(source) {
    const data = new TextEncoder().encode(source);
    const p = vanta.alloc(data.length);
    new Uint8Array(vanta.memory.buffer, p, data.length).set(data);
    vanta.run(p, data.length, 1);
    const out = new Uint8Array(vanta.memory.buffer, vanta.result_ptr(), vanta.result_len());
    return JSON.parse(new TextDecoder().decode(out));
}

const fs = new VantaRun.MemoryFs();
fs.mkdirs("/tmp");
for (const [path, b64] of Object.entries(files)) fs.writeFile(path, Buffer.from(b64, "base64"));

const dir = join(root, "tests/compiler/run");
let pass = 0;
const failures = [];
for (const name of readdirSync(dir).filter((n) => n.endsWith(".va")).sort()) {
    const src = readFileSync(join(dir, name), "utf8");
    const want = src.split("\n").filter((l) => l.startsWith("//>")).map((l) => l.replace(/^\/\/> ?/, "")).join("\n");
    const wantExit = Number((/^\/\/\? exit (\d+)/m.exec(src) || [0, 0])[1]);

    const checked = toC(src);
    if (!checked.ok) { failures.push(`${name}: does not check:\n${checked.output}`); continue; }

    fs.writeFile("/tmp/main.c", checked.c);
    fs.remove("/tmp/main.wasm");
    let ccOut = "";
    const ccCode = VantaRun.run(cc, {
        fs,
        args: ["--stack-size=8388608", "-o", "/tmp/main.wasm", "/tmp/main.c", "/usr/lib/vanta_rt.o"],
        onOutput: (t) => { ccOut += t; },
    });
    const wasm = fs.readFile("/tmp/main.wasm");
    if (ccCode !== 0 || !wasm) {
        failures.push(`${name}: wcc failed:\n${ccOut.split("\n").filter((l) => !/warning/.test(l)).slice(0, 6).join("\n")}`);
        continue;
    }

    let out = "";
    let code;
    try {
        code = VantaRun.run(new WebAssembly.Module(wasm), { onOutput: (t, isErr) => { if (!isErr) out += t; } });
    } catch (e) {
        failures.push(`${name}: crashed: ${e.message}`);
        continue;
    }
    if (out.replace(/\n$/, "") === want && code === wantExit) {
        pass++;
    } else {
        failures.push(`${name}: exit ${code} (want ${wantExit})\n--- got\n${out}--- want\n${want}`);
    }
}
// The examples in the playground's menu must compile and run without errors
// ("Find the mistakes" has errors on purpose).
const examplesJs = readFileSync(join(root, "playground/web/examples.js"), "utf8");
const examples = new Function(examplesJs + "\nreturn VANTA_EXAMPLES;")();
for (const ex of examples) {
    if (ex.name === "Find the mistakes") continue;
    const checked = toC(ex.code);
    if (!checked.ok) { failures.push(`example "${ex.name}": does not check:\n${checked.output}`); continue; }
    fs.writeFile("/tmp/main.c", checked.c);
    fs.remove("/tmp/main.wasm");
    let ccOut = "";
    VantaRun.run(cc, { fs, args: ["--stack-size=8388608", "-o", "/tmp/main.wasm", "/tmp/main.c", "/usr/lib/vanta_rt.o"], onOutput: (t) => { ccOut += t; } });
    const wasm = fs.readFile("/tmp/main.wasm");
    if (!wasm) { failures.push(`example "${ex.name}": wcc failed:\n${ccOut.slice(0, 600)}`); continue; }
    let out = "";
    const code = VantaRun.run(new WebAssembly.Module(wasm), { stdin: "Ada\nLin\n", onOutput: (t) => { out += t; } });
    if (code !== 0) failures.push(`example "${ex.name}": exit ${code}\n${out}`);
    else pass++;
}

for (const f of failures) console.log("FAIL " + f + "\n");
console.log(`playground: ${pass} passed, ${failures.length} failed`);
process.exit(failures.length ? 1 : 0);
