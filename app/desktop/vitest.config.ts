import { defineConfig } from "vitest/config";

// Unit tests for pure lib modules only (no DOM rendering); component
// coverage lives in the browser harnesses under /tmp (not committed).
export default defineConfig({
	test: {
		include: ["src/**/*.test.ts"],
		environment: "node",
	},
});
