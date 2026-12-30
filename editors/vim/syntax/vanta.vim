" Vim syntax file for the Vanta programming language (v0.1.0).
if exists("b:current_syntax")
  finish
endif

syn keyword vantaControl when else while each in break continue return match yield defer try ask fail spawn await task
syn keyword vantaKeyword module use as with impl for const var static property init deinit claim region by compile require ensure assert unsafe extern export is test
syn keyword vantaDecl func type enum interface alias nextgroup=vantaName skipwhite
syn keyword vantaModifier public private internal mut own ref
syn keyword vantaConstant true false none null
syn keyword vantaSelf self
syn keyword vantaPrimitive i8 i16 i32 i64 isize u8 u16 u32 u64 usize f32 f64 bool char str void never span ptr dyn String
syn match vantaName "\h\w*" contained
syn match vantaType "\<[A-Z]\w*\>"
syn match vantaNumber "\<\(0x[0-9A-Fa-f_]\+\|0b[01_]\+\|0o[0-7_]\+\|\d[0-9_]*\)\([iu]\(8\|16\|32\|64\|size\)\)\=\>"
syn match vantaFloat "\<\d[0-9_]*\.\d[0-9_]*\([eE][+-]\=\d\+\)\=\(f32\|f64\)\=\>"
syn match vantaEscape "\\\(n\|r\|t\|0\|\\\|\"\|'\|x\x\x\)" contained
syn region vantaString start=+"+ skip=+\\\\\|\\"+ end=+"+ contains=vantaEscape
syn match vantaChar "'\(\\.\|[^'\\]\)\+'"
syn match vantaOperator "->\|=>\|??\|\.\.=\=\|+%\|-%\|\*%"
syn keyword vantaTodo TODO FIXME XXX NOTE contained
syn match vantaDocComment "///.*$" contains=vantaTodo
syn match vantaComment "//\([^/].*\)\=$" contains=vantaTodo
syn region vantaBlockComment start="/\*" end="\*/" contains=vantaTodo

hi def link vantaControl Conditional
hi def link vantaKeyword Keyword
hi def link vantaDecl Keyword
hi def link vantaModifier StorageClass
hi def link vantaConstant Constant
hi def link vantaSelf Identifier
hi def link vantaPrimitive Type
hi def link vantaType Type
hi def link vantaName Function
hi def link vantaNumber Number
hi def link vantaFloat Float
hi def link vantaString String
hi def link vantaChar Character
hi def link vantaEscape SpecialChar
hi def link vantaOperator Operator
hi def link vantaComment Comment
hi def link vantaBlockComment Comment
hi def link vantaDocComment SpecialComment
hi def link vantaTodo Todo

let b:current_syntax = "vanta"
