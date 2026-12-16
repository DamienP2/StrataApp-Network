// Reprend web/maquettes/reseau-data.json depuis Network en démo (les mêmes adresses d'API), et les
// façades des marques que la démo ne simule pas (Netgear, Aruba : web/maquettes/reseau-faces.json,
// d'après le catalogue).
// Usage : STRATA_NETWORK_DEMO=1 STRATA_NETWORK_DEV=1 … cargo run --release (port 8110), puis
// node docs/maquettes/capture-reseau.mjs [http://localhost:8110]
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const here = path.dirname(new URL(import.meta.url).pathname);
const root = path.resolve(here, '..', '..');
const file = path.join(root, 'web', 'maquettes', 'reseau-data.json');
const base = process.argv[2] ?? 'http://localhost:8110';
const data = JSON.parse(fs.readFileSync(file, 'utf8'));
for (const key of Object.keys(data)) {
  const r = await fetch(base + key);
  if (!r.ok) {
    console.warn(`${key} : ${r.status}`);
    continue;
  }
  data[key] = await r.json();
}
fs.writeFileSync(file, JSON.stringify(data));
const faces = path.join(root, 'web', 'maquettes', 'reseau-faces.json');
execFileSync('cargo', ['test', '--release', 'mockup_faceplates', '--', '--ignored'], { cwd: root, stdio: 'inherit', env: { ...process.env, MAQUETTE_FACES: faces } });
console.log(`reseau-data.json : ${Object.keys(data).length} réponses ; reseau-faces.json`);
