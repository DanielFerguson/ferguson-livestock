import inertia from '@inertiajs/vite';
import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import laravel from 'laravel-vite-plugin';
import { local } from 'laravel-vite-plugin/fonts';
import { defineConfig, lazyPlugins } from 'vite-plus';

export default defineConfig({
    lint: {
        ignorePatterns: ['public/**', 'bootstrap/ssr/**', 'storage/**', 'target/**', 'scripts/**'],
        options: { denyWarnings: true, typeAware: true, typeCheck: true },
    },
    fmt: {
        printWidth: 120,
        tabWidth: 4,
        singleQuote: true,
        ignorePatterns: ['**/*.md', 'resources/views/**'],
    },
    plugins: lazyPlugins(() => [
        laravel({
            input: [
                'resources/css/app.css',
                'resources/css/admin.css',
                'resources/js/drop-status.js',
                'resources/js/order-form.js',
                'resources/js/show-results.js',
                'resources/js/app.tsx',
            ],
            assets: ['resources/images/generated/**'],
            refresh: ['resources/views/**'],
            // The Rust server uses HTTP by default.
            detectTls: false,
            fonts: [
                local('Source Sans 3', {
                    alias: 'source-sans',
                    variants: [{ src: 'resources/fonts/source-sans-3-latin-wght-normal.woff2', weight: '200 900' }],
                    fallbacks: ['Arial', 'sans-serif'],
                }),
                local('Cormorant Garamond', {
                    alias: 'cormorant',
                    variants: [{ src: 'resources/fonts/cormorant-garamond-latin-600-normal.woff2', weight: 600 }],
                    fallbacks: ['Georgia', 'serif'],
                }),
                local('Caveat', {
                    alias: 'caveat',
                    variants: [{ src: 'resources/fonts/caveat-latin-400-normal.woff2', weight: 400 }],
                    preload: false,
                    fallbacks: ['cursive'],
                }),
            ],
        }),
        inertia(),
        react(),
        tailwindcss(),
    ]),
    server: {
        host: 'localhost',
        watch: { ignored: ['**/storage/**', '**/target/**'] },
    },
});
