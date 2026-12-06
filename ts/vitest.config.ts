import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    setupFiles: ["vitest-spock/node/setup"],
    testTimeout: 600_000,
    fileParallelism: false,
  },
});
