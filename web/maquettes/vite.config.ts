// Les maquettes : vite build --config maquettes/vite.config.ts, MAQUETTE=reseau (par défaut)
// (voir docs/maquettes/build-reseau.mjs).
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

export default defineConfig({
  root: import.meta.dirname,
  base: './',
  plugins: [react()],
  // Les propositions (proposition/) remplacent les pages de l'appli dans la maquette seulement.
  resolve: {
    dedupe: ['react', 'react-dom', 'zustand', 'lucide-react'],
    alias: [{ find: /^\.\/(Multicast|Switches)$/, replacement: `${import.meta.dirname}/proposition/$1.tsx` }],
  },
  build: { outDir: process.env.MAQUETTE_OUT ?? 'dist', emptyOutDir: true, assetsInlineLimit: 100_000_000, cssCodeSplit: false, rolldownOptions: { input: `${process.env.MAQUETTE ?? 'reseau'}.html`, output: { codeSplitting: false } } },
});
