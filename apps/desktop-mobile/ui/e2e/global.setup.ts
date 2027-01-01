import { execSync } from 'child_process';
export default async function globalSetup() { execSync('rm -rf /tmp/shoebox-e2e'); }
