import tailwindcss from '@tailwindcss/vite';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig, loadEnv } from 'vite';

export default defineConfig(({ mode }) => {
	// Where `pnpm dev` proxies /api to. Set AMBI_PI_DEV_API in .env.local to
	// develop against a Pi on the network, e.g. http://10.0.0.10:3001. It's not
	// VITE_-prefixed, so it never ends up in the built app.
	const env = loadEnv(mode, '.', '');
	const apiTarget = env.AMBI_PI_DEV_API || 'http://127.0.0.1:3001';

	return {
		plugins: [tailwindcss(), sveltekit()],
		server: {
			proxy: {
				'/api': {
					target: apiTarget,
					changeOrigin: true
				}
			}
		}
	};
});
