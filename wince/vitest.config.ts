import path from 'node:path';
import { defineConfig } from 'vitest/config';

export default defineConfig({
	root: import.meta.dirname,
	resolve: { alias: { '@': path.resolve(import.meta.dirname, 'src') } },
	test: {
		include: ['src/**/*.test.ts', 'tests/**/*.test.ts'],
		environment: 'node',
		testTimeout: 60_000,
	},
});
