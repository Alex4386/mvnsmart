These `.def` files come from the mingw-w64 project (`mingw-w64-crt/libce/`). They are distributed under the Zope Public License 2.1; see https://github.com/mirror/mingw-w64/blob/master/COPYING.

They map Windows CE DLL export ordinals to names. `../gen-ordinals.mjs` turns them into `src/coredll/ordinals.gen.ts`.
