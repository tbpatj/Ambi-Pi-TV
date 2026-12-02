import adapter from '@sveltejs/adapter-static';

/** @type {import('@sveltejs/kit').Config} */
const config = {
	kit: {
		// Built as a single-page app and embedded in the Rust server binary
		// (ambi-pi-server serves it alongside /api). `fallback` makes every
		// unknown path load index.html so client-side routing handles it.
		adapter: adapter({ fallback: 'index.html' })
	}
};

export default config;
