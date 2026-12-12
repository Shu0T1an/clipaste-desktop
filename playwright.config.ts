import { defineQaConfig } from 'qa-toolkit/playwright/base.config';

const baseURL = 'http://localhost:1420';

export default defineQaConfig({
  testDir: './tests/e2e',
  baseURL,
  webServer: {
    command: 'npm run dev',
    url: baseURL,
    reuseExistingServer: !process.env.CI,
  },
});
