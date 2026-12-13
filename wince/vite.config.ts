import path from 'node:path';
import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'vite';

/** Cross-origin isolation: enables SharedArrayBuffer and high-resolution timers in the worker. */
const ISOLATION_HEADERS = {
	'Cross-Origin-Opener-Policy': 'same-origin',
	'Cross-Origin-Embedder-Policy': 'require-corp',
};

// The WinCE shell. Root is wince/, separate from the RetroTick app at the repo root.
export default defineConfig({
	root: import.meta.dirname,
	base: './',
	plugins: [react(), tailwindcss()],
	resolve: { alias: { '@': path.resolve(import.meta.dirname, 'src') } },
	worker: { format: 'es' },
	build: {
		outDir: 'dist',
		emptyOutDir: true,
		target: 'es2022',
	},
	server: { headers: ISOLATION_HEADERS },
	preview: { headers: ISOLATION_HEADERS },
});
