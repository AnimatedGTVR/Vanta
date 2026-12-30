// Runs a compiled Vanta program (WebAssembly from wcc) in the browser.
//
// The program uses WASI for output, input, the clock and its exit code, and
// two "vanta" imports for exact float formatting and parsing (see VT_WEB in
// runtime/vanta_rt.c). Works in a Web Worker, a page, or Node.
(function (root) {
    "use strict";

    class Exit {
        constructor(code) { this.code = code; }
    }

    // Shortest text that reads back as the same value: the same layout as the
    // native runtime (`10.0`, `0.001`, `1.5e301`).
    function formatFloat(v, isF32) {
        if (Number.isNaN(v)) return "nan";
        if (v === Infinity) return "inf";
        if (v === -Infinity) return "-inf";
        if (v === 0) return Object.is(v, -0) ? "-0.0" : "0.0";
        let sci = v.toExponential();
        if (isF32) {
            for (let p = 0; p < 9; p++) {
                const t = v.toExponential(p);
                if (Math.fround(Number(t)) === v) { sci = t; break; }
            }
        }
        const m = /^(-?)(\d)(?:\.(\d+))?e([+-]\d+)$/.exec(sci);
        const neg = m[1];
        let digits = m[2] + (m[3] || "");
        const exp = Number(m[4]);
        digits = digits.replace(/0+$/, "") || "0";
        let out;
        if (exp >= -5 && exp < 17) {
            if (exp < 0) {
                out = "0." + "0".repeat(-exp - 1) + digits;
            } else {
                const whole = digits.slice(0, exp + 1).padEnd(exp + 1, "0");
                const frac = digits.slice(exp + 1) || "0";
                out = whole + "." + frac;
            }
        } else {
            out = digits[0] + (digits.length > 1 ? "." + digits.slice(1) : "") + "e" + exp;
        }
        return neg + out;
    }

    // Like C's strtod on the whole text: a decimal number, inf or nan.
    function parseFloatText(s) {
        const t = s.trim();
        if (/^[+-]?(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?$/.test(t)) return Number(t);
        if (/^[+-]?(inf|infinity)$/i.test(t)) return t[0] === "-" ? -Infinity : Infinity;
        if (/^[+-]?nan$/i.test(t)) return NaN;
        return null;
    }

    // An in-memory file system: absolute paths ("/usr/include/stdio.h") to bytes.
    class MemoryFs {
        constructor() {
            this.files = new Map();
            this.dirs = new Set(["/"]);
        }
        static normalize(path) {
            const parts = [];
            for (const p of path.split("/")) {
                if (p === "" || p === ".") continue;
                if (p === "..") parts.pop(); else parts.push(p);
            }
            return "/" + parts.join("/");
        }
        mkdirs(path) {
            let cur = "";
            for (const p of MemoryFs.normalize(path).split("/").filter(Boolean)) {
                cur += "/" + p;
                this.dirs.add(cur);
            }
        }
        writeFile(path, data) {
            const p = MemoryFs.normalize(path);
            this.mkdirs(p.slice(0, p.lastIndexOf("/")) || "/");
            this.files.set(p, typeof data === "string" ? new TextEncoder().encode(data) : data);
        }
        readFile(path) { return this.files.get(MemoryFs.normalize(path)); }
        remove(path) { this.files.delete(MemoryFs.normalize(path)); }
    }

    // options: { stdin: string, onOutput(text, isError), args: [string],
    //            env: {NAME: value}, fs: MemoryFs (seen as "/") }
    // Returns the exit code.
    function run(module, options) {
        const opts = options || {};
        const fs = opts.fs || null;
        const envList = Object.entries(opts.env || {}).map(([k, v]) => k + "=" + v);
        const encoder = new TextEncoder();
        const decoder = new TextDecoder();
        const stdin = encoder.encode(opts.stdin || "");
        let stdinPos = 0;
        const args = ["main"].concat(opts.args || []);
        let memory = null;
        const view = () => new DataView(memory.buffer);
        const bytes = () => new Uint8Array(memory.buffer);
        const ENOSYS = 52, EBADF = 8, ENOENT = 44, EEXIST = 20, EISDIR = 31, ENOTDIR = 54, EINVAL = 28;
        // Open files: fd -> { path, pos, append } (fd 3 is the preopened root "/").
        const open = new Map();
        let nextFd = 4;
        const str = (p, n) => decoder.decode(bytes().subarray(p, p + n));
        const resolve = (dirFd, p, n) => MemoryFs.normalize((dirFd === 3 ? "/" : "/") + str(p, n));

        function filestat(path, outPtr) {
            bytes().fill(0, outPtr, outPtr + 64);
            if (fs.dirs.has(path)) {
                view().setUint8(outPtr + 16, 3);           // directory
            } else if (fs.files.has(path)) {
                view().setUint8(outPtr + 16, 4);           // regular file
                view().setBigUint64(outPtr + 32, BigInt(fs.files.get(path).length), true);
            } else {
                return ENOENT;
            }
            view().setBigUint64(outPtr + 24, 1n, true);    // nlink
            return 0;
        }

        function putStrings(list, ptrs, buf) {
            let p = buf;
            list.forEach((s, i) => {
                const b = encoder.encode(s + "\0");
                view().setUint32(ptrs + 4 * i, p, true);
                bytes().set(b, p);
                p += b.length;
            });
            return 0;
        }

        const wasi = {
            args_sizes_get(countPtr, sizePtr) {
                view().setUint32(countPtr, args.length, true);
                view().setUint32(sizePtr, args.reduce((n, a) => n + encoder.encode(a).length + 1, 0), true);
                return 0;
            },
            args_get(ptrs, buf) { return putStrings(args, ptrs, buf); },
            environ_sizes_get(countPtr, sizePtr) {
                view().setUint32(countPtr, envList.length, true);
                view().setUint32(sizePtr, envList.reduce((n, a) => n + encoder.encode(a).length + 1, 0), true);
                return 0;
            },
            environ_get(ptrs, buf) { return putStrings(envList, ptrs, buf); },
            random_get(p, n) {
                crypto.getRandomValues(bytes().subarray(p, p + n));
                return 0;
            },
            clock_time_get(id, precision, outPtr) {
                const ns = id === 1
                    ? BigInt(Math.round(performance.now() * 1e6))
                    : BigInt(Date.now()) * 1000000n;
                view().setBigUint64(outPtr, ns, true);
                return 0;
            },
            fd_write(fd, iovs, count, writtenPtr) {
                if (open.has(fd)) {
                    const f = open.get(fd);
                    let data = fs.files.get(f.path) || new Uint8Array(0);
                    let total = 0;
                    for (let i = 0; i < count; i++) {
                        const p = view().getUint32(iovs + 8 * i, true);
                        const n = view().getUint32(iovs + 8 * i + 4, true);
                        if (f.append) f.pos = data.length;
                        if (f.pos + n > data.length) {
                            const grown = new Uint8Array(Math.max(f.pos + n, data.length * 2));
                            grown.set(data);
                            data = grown.subarray(0, f.pos + n);
                        }
                        data.set(bytes().subarray(p, p + n), f.pos);
                        f.pos += n;
                        total += n;
                    }
                    fs.files.set(f.path, data);
                    view().setUint32(writtenPtr, total, true);
                    return 0;
                }
                if (fd !== 1 && fd !== 2) return EBADF;
                let text = "", total = 0;
                for (let i = 0; i < count; i++) {
                    const p = view().getUint32(iovs + 8 * i, true);
                    const n = view().getUint32(iovs + 8 * i + 4, true);
                    text += decoder.decode(bytes().subarray(p, p + n), { stream: true });
                    total += n;
                }
                if (opts.onOutput) opts.onOutput(text, fd === 2);
                view().setUint32(writtenPtr, total, true);
                return 0;
            },
            fd_read(fd, iovs, count, readPtr) {
                if (open.has(fd)) {
                    const f = open.get(fd);
                    const data = fs.files.get(f.path) || new Uint8Array(0);
                    let total = 0;
                    for (let i = 0; i < count; i++) {
                        const p = view().getUint32(iovs + 8 * i, true);
                        const n = view().getUint32(iovs + 8 * i + 4, true);
                        const chunk = data.subarray(f.pos, f.pos + n);
                        bytes().set(chunk, p);
                        f.pos += chunk.length;
                        total += chunk.length;
                        if (chunk.length < n) break;
                    }
                    view().setUint32(readPtr, total, true);
                    return 0;
                }
                if (fd !== 0) return EBADF;
                let total = 0;
                for (let i = 0; i < count; i++) {
                    const p = view().getUint32(iovs + 8 * i, true);
                    const n = view().getUint32(iovs + 8 * i + 4, true);
                    const chunk = stdin.subarray(stdinPos, stdinPos + n);
                    bytes().set(chunk, p);
                    stdinPos += chunk.length;
                    total += chunk.length;
                    if (chunk.length < n) break;
                }
                view().setUint32(readPtr, total, true);
                return 0;
            },
            fd_close(fd) { open.delete(fd); return 0; },
            fd_seek(fd, offset, whence, outPtr) {
                const f = open.get(fd);
                if (!f) return fd <= 2 ? ENOSYS : EBADF;
                const size = (fs.files.get(f.path) || []).length;
                const base = whence === 0 ? 0 : whence === 1 ? f.pos : size;
                const pos = base + Number(offset);
                if (pos < 0) return EINVAL;
                f.pos = pos;
                view().setBigUint64(outPtr, BigInt(pos), true);
                return 0;
            },
            fd_tell(fd, outPtr) {
                const f = open.get(fd);
                if (!f) return EBADF;
                view().setBigUint64(outPtr, BigInt(f.pos), true);
                return 0;
            },
            fd_filestat_get(fd, outPtr) {
                if (open.has(fd)) return filestat(open.get(fd).path, outPtr);
                if (fd === 3 && fs) return filestat("/", outPtr);
                if (fd > 2) return EBADF;
                // Standard streams are character devices (filetype 2).
                bytes().fill(0, outPtr, outPtr + 64);
                view().setUint8(outPtr + 16, 2);
                return 0;
            },
            fd_fdstat_get(fd, outPtr) {
                bytes().fill(0, outPtr, outPtr + 24);
                const type = fd <= 2 ? 2 : fd === 3 ? 3 : open.has(fd) ? 4 : -1;
                if (type < 0) return EBADF;
                view().setUint8(outPtr, type);
                view().setBigUint64(outPtr + 8, 0xffffffffn, true);
                view().setBigUint64(outPtr + 16, 0xffffffffn, true);
                return 0;
            },
            fd_prestat_get(fd, outPtr) {
                if (!fs || fd !== 3) return EBADF;
                view().setUint32(outPtr, 0, true);          // a directory
                view().setUint32(outPtr + 4, 1, true);      // name length of "/"
                return 0;
            },
            fd_prestat_dir_name(fd, p, n) {
                if (!fs || fd !== 3) return EBADF;
                bytes().set(encoder.encode("/").subarray(0, n), p);
                return 0;
            },
            path_open(dirFd, dirflags, p, n, oflags, rightsBase, rightsInh, fdflags, fdPtr) {
                if (!fs) return ENOENT;
                const path = resolve(dirFd, p, n);
                const CREAT = 1, DIRECTORY = 2, EXCL = 4, TRUNC = 8, APPEND = 1;
                if (fs.dirs.has(path)) {
                    if (oflags & (CREAT | TRUNC)) return EISDIR;
                } else if (oflags & DIRECTORY) {
                    return fs.files.has(path) ? ENOTDIR : ENOENT;
                } else if (fs.files.has(path)) {
                    if ((oflags & CREAT) && (oflags & EXCL)) return EEXIST;
                    if (oflags & TRUNC) fs.files.set(path, new Uint8Array(0));
                } else {
                    if (!(oflags & CREAT)) return ENOENT;
                    const parent = path.slice(0, path.lastIndexOf("/")) || "/";
                    if (!fs.dirs.has(parent)) return ENOENT;
                    fs.files.set(path, new Uint8Array(0));
                }
                const fd = nextFd++;
                open.set(fd, { path, pos: 0, append: (fdflags & APPEND) !== 0 });
                view().setUint32(fdPtr, fd, true);
                return 0;
            },
            path_filestat_get(dirFd, flags, p, n, outPtr) {
                if (!fs) return ENOENT;
                return filestat(resolve(dirFd, p, n), outPtr);
            },
            path_unlink_file(dirFd, p, n) {
                const path = resolve(dirFd, p, n);
                if (!fs || !fs.files.has(path)) return ENOENT;
                fs.files.delete(path);
                return 0;
            },
            path_create_directory(dirFd, p, n) {
                const path = resolve(dirFd, p, n);
                if (!fs) return ENOENT;
                if (fs.dirs.has(path) || fs.files.has(path)) return EEXIST;
                fs.dirs.add(path);
                return 0;
            },
            path_remove_directory(dirFd, p, n) {
                const path = resolve(dirFd, p, n);
                if (!fs || !fs.dirs.has(path)) return ENOENT;
                fs.dirs.delete(path);
                return 0;
            },
            path_rename(fromFd, fp, fn, toFd, tp, tn) {
                const from = resolve(fromFd, fp, fn), to = resolve(toFd, tp, tn);
                if (!fs || !fs.files.has(from)) return ENOENT;
                fs.files.set(to, fs.files.get(from));
                fs.files.delete(from);
                return 0;
            },
            sched_yield() { return 0; },
            proc_exit(code) { throw new Exit(code); },
        };

        const vanta = {
            format_float(v, isF32, out, cap) {
                const b = encoder.encode(formatFloat(v, isF32 !== 0));
                const n = Math.min(b.length, cap);
                bytes().set(b.subarray(0, n), out);
                return n;
            },
            parse_float(p, n, outPtr) {
                const v = parseFloatText(decoder.decode(bytes().subarray(p, p + n)));
                if (v === null) return 0;
                view().setFloat64(outPtr, v, true);
                return 1;
            },
        };

        // Anything else the module imports reports "not supported".
        const imports = { wasi_snapshot_preview1: wasi, vanta };
        for (const imp of WebAssembly.Module.imports(module)) {
            if (imp.kind !== "function") continue;
            imports[imp.module] = imports[imp.module] || {};
            if (!imports[imp.module][imp.name]) imports[imp.module][imp.name] = () => ENOSYS;
        }
        const instance = new WebAssembly.Instance(module, imports);
        memory = instance.exports.memory;
        try {
            instance.exports._start();
            return 0;
        } catch (e) {
            if (e instanceof Exit) return e.code;
            throw e;
        }
    }

    const api = { run, MemoryFs, formatFloat, parseFloatText };
    if (typeof module !== "undefined" && module.exports) {
        module.exports = api;
    } else {
        root.VantaRun = api;
    }
})(typeof self !== "undefined" ? self : this);
