import { defineConfig } from 'vite';
import preact from '@preact/preset-vite';
import tailwindcss from '@tailwindcss/vite';

// The WinCE shell. Root is wince/, separate from the RetroTick app at the repo root.
export default defineConfig({
	root: __dirname,
	base: './',
	plugins: [preact(), tailwindcss()],
	worker: { format: 'es' },
	build: {
		outDir: 'dist',
		emptyOutDir: true,
		target: 'es2022',
	},
	server: {
		headers: {
			// Cross-origin isolation: enables SharedArrayBuffer and high-resolution timers in the worker.
			'Cross-Origin-Opener-Policy': 'same-origin',
			'Cross-Origin-Embedder-Policy': 'require-corp',
		},
	},
	preview: {
		headers: {
			'Cross-Origin-Opener-Policy': 'same-origin',
			'Cross-Origin-Embedder-Policy': 'require-corp',
		},
	},
});
