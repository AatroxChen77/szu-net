import { defineConfig } from "@playwright/test";
export default defineConfig({
  testDir: "./e2e",
  workers: 1,
  webServer: {
    command: "pnpm exec vite preview --host 127.0.0.1 --port 1427 --strictPort",
    url: "http://127.0.0.1:1427",
  },
  use: {
    baseURL: "http://127.0.0.1:1427",
    channel: process.platform === "win32" ? "msedge" : undefined,
  },
});
