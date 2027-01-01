// Syntax highlighting for ```vanta code blocks in the Vanta book.
// mdBook bundles highlight.js; this registers a Vanta grammar with it and
// highlights the Vanta blocks again once the page has loaded.
(function () {
    "use strict";
    if (typeof hljs === "undefined") {
        return;
    }

    function vanta(hljs) {
        const KEYWORDS = {
            keyword:
                "alias as ask assert await break by claim compile const continue defer deinit " +
                "each else ensure enum export extern fail for func impl in init interface internal " +
                "is match module mut own private property public ref region require return static " +
                "test try type unsafe use using var when while with yield spawn task distinct get set",
            literal: "true false none null self Self",
            type:
                "int float string i8 i16 i32 i64 isize u8 u16 u32 u64 usize f32 f64 bool char str void never " +
                "span ptr dyn String List Map Set",
            built_in: "addr panic sizeof alignof zeroed raw_span raw_str utf8_str volatile_load volatile_store ok err some"
        };
        const STRING = {
            className: "string",
            begin: '"',
            end: '"',
            contains: [
                { className: "meta", begin: /\\(u\{[0-9a-fA-F]{1,6}\}|x[0-9a-fA-F]{2}|.)/ },
                { className: "subst", begin: /\{/, end: /\}/ }
            ]
        };
        const CHAR = { className: "string", begin: /'(\\(u\{[0-9a-fA-F]{1,6}\}|x[0-9a-fA-F]{2}|.)|[^'\\])'/ };
        const NUMBER = {
            className: "number",
            variants: [
                { begin: /\b0x[0-9a-fA-F_]+/ },
                { begin: /\b0b[01_]+/ },
                { begin: /\b0o[0-7_]+/ },
                { begin: /\b\d[\d_]*(\.\d[\d_]*)?([eE][+-]?\d+)?/ }
            ]
        };
        // Written for highlight.js 10 (bundled with mdBook): `className`, `beginKeywords`.
        return {
            name: "Vanta",
            aliases: ["va"],
            keywords: KEYWORDS,
            contains: [
                hljs.COMMENT(/\/\/\/(?!\/)/, /$/, { className: "doctag" }),
                hljs.C_LINE_COMMENT_MODE,
                hljs.COMMENT(/\/\*/, /\*\//, { contains: ["self"] }),
                STRING,
                CHAR,
                NUMBER,
                {
                    className: "function",
                    beginKeywords: "func",
                    end: /[(\[]/,
                    excludeEnd: true,
                    contains: [hljs.UNDERSCORE_TITLE_MODE]
                },
                {
                    className: "class",
                    beginKeywords: "type enum interface alias",
                    end: /\[|=|$/,
                    excludeEnd: true,
                    contains: [hljs.UNDERSCORE_TITLE_MODE]
                },
                { className: "type", begin: /\b[A-Z][A-Za-z0-9_]*\b/, relevance: 0 }
            ]
        };
    }

    hljs.registerLanguage("vanta", vanta);

    function highlightAll() {
        const blocks = document.querySelectorAll("code.language-vanta");
        for (const block of blocks) {
            // Undo highlighting done before the language was registered.
            block.textContent = block.textContent;
            block.classList.remove("hljs");
            delete block.dataset.highlighted;
            if (hljs.highlightElement) {
                hljs.highlightElement(block);
            } else {
                hljs.highlightBlock(block);
            }
            block.classList.add("hljs");
        }
    }

    if (document.readyState === "loading") {
        document.addEventListener("DOMContentLoaded", highlightAll);
    } else {
        highlightAll();
    }
})();
