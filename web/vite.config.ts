// L'interface de Strata Network. `npm run dev` : avec strata-network lancé à côté (NETWORK,
// sinon http://127.0.0.1:8110). `npm run build` : dist/, embarqué dans le binaire strata-network.
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

const network = process.env.NETWORK ?? 'http://127.0.0.1:8110';

export default defineConfig({
  plugins: [react()],
  resolve: { dedupe: ['react', 'react-dom', 'zustand', 'lucide-react'] },
  build: { assetsDir: 'assets' },
  server: { proxy: { '/api': { target: network } } },
});
