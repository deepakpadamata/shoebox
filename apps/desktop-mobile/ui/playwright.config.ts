import { defineConfig } from '@playwright/test';
export default defineConfig({
  testDir: './e2e',
  globalSetup: './e2e/global.setup.ts',
  timeout: 180_000,
  use: { baseURL: 'http://localhost:1420' },
  webServer: [
    { command: 'cargo run -p desktop-mobile --features http --bin desktop-dev-server -- --data-dir /tmp/shoebox-e2e --local-only --listen 127.0.0.1:1421', port: 1421, reuseExistingServer: true, timeout: 600_000 },
    { command: 'npm run dev', port: 1420, reuseExistingServer: true, timeout: 120_000 },
  ],
});
