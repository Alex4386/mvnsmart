import { defineConfig } from 'vitest/config';

export default defineConfig({
	root: __dirname,
	test: {
		include: ['src/**/*.test.ts', 'tests/**/*.test.ts'],
		environment: 'node',
		testTimeout: 60_000,
	},
});
