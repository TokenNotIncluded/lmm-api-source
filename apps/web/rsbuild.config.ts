import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

import { defineConfig, loadEnv } from '@rsbuild/core'
import { pluginReact } from '@rsbuild/plugin-react'
import { pluginTailwindcss } from '@rsbuild/plugin-tailwindcss'
import { tanstackRouter } from '@tanstack/router-plugin/rspack'

const __dirname = path.dirname(fileURLToPath(import.meta.url))

function siteIconUrl(filename: string) {
  const icon = readFileSync(path.join(__dirname, 'public', filename))
  const revision = createHash('sha256').update(icon).digest('hex').slice(0, 12)
  return `/${filename}?v=${revision}`
}

export default defineConfig(({ envMode }) => {
  const env = loadEnv({ mode: envMode, prefixes: ['VITE_'] })
  const serverUrl =
    process.env.VITE_REACT_APP_SERVER_URL ||
    env.rawPublicVars.VITE_REACT_APP_SERVER_URL ||
    'http://localhost:3000'

  const isProd = envMode === 'production'
  const ssmcpEdition = process.env.LMM_WEB_EDITION === 'ssmcp'
  const personaDebugEnabled =
    !ssmcpEdition && !isProd && process.env.LMM_ENABLE_PERSONA_DEBUG === '1'
  const devProxy = personaDebugEnabled
    ? {}
    : (Object.fromEntries(
        (['/api', '/core', '/health', '/mj', '/pg', '/mcp'] as const).map(
          (key) => [key, { target: serverUrl, changeOrigin: true }]
        )
      ) as Record<string, { target: string; changeOrigin: boolean }>)

  return {
    plugins: [pluginReact(), pluginTailwindcss({ optimize: false })],
    // Rsbuild 2: replaces deprecated `performance.chunkSplit` (RSPack 2 aligned)
    splitChunks: {
      preset: 'default',
      cacheGroups: {
        'vendor-react': {
          test: /node_modules[\\/](react|react-dom)[\\/]/,
          name: 'vendor-react',
          chunks: 'all',
          priority: 0,
          enforce: true,
        },
        'vendor-ui-primitives': {
          test: /node_modules[\\/](@base-ui|@radix-ui)[\\/]/,
          name: 'vendor-ui-primitives',
          chunks: 'all',
          priority: 0,
          enforce: true,
        },
        'vendor-tanstack': {
          test: /node_modules[\\/]@tanstack[\\/]/,
          name: 'vendor-tanstack',
          chunks: 'all',
          priority: 0,
          enforce: true,
        },
      },
    },
    source: {
      define: {
        ...env.publicVars,
        __LMM_PERSONA_DEBUG__: JSON.stringify(personaDebugEnabled),
        'import.meta.env.VITE_LMM_WEB_EDITION': JSON.stringify(
          ssmcpEdition ? 'ssmcp' : 'full'
        ),
      },
      entry: {
        // The persona harness is a separate development-only entry. Production
        // builds never import its auth fixtures or request adapter, even when a
        // deployment environment accidentally retains the debug flag.
        index: ssmcpEdition
          ? './src/ssmcp-main.tsx'
          : personaDebugEnabled
            ? './src/debug-main.tsx'
            : './src/main.tsx',
      },
    },
    resolve: {
      alias: {
        '@': path.resolve(__dirname, './src'),
      },
    },
    html: {
      template: './index.html',
      templateParameters: { ssmcpEdition },
      tags: (tags) => [
        // Rsbuild discovers public/favicon.ico automatically. Replace its tag
        // while keeping the file available to clients that request it directly.
        ...tags.filter(
          (tag) => tag.tag !== 'link' || tag.attrs?.rel !== 'icon'
        ),
        {
          tag: 'link',
          attrs: {
            rel: 'icon',
            type: 'image/svg+xml',
            href: siteIconUrl('lmm-api-mark.svg'),
          },
        },
        {
          tag: 'link',
          attrs: {
            rel: 'apple-touch-icon',
            href: siteIconUrl('apple-touch-icon.png'),
          },
        },
      ],
    },
    dev: {
      // The debug entry must install its in-memory transport before importing
      // the app. Eagerly compile that import so a cold browser session cannot
      // remain suspended on Rsbuild's lazy-compilation proxy.
      lazyCompilation: personaDebugEnabled
        ? false
        : { imports: true, entries: false },
    },
    server: {
      // Both editions use the same root public assets and discovery files.
      ...(ssmcpEdition ? { publicDir: false as const } : {}),
      // The synthetic identity harness is deliberately loopback-only.
      host: personaDebugEnabled ? '127.0.0.1' : '0.0.0.0',
      strictPort: false,
      proxy: devProxy,
    },
    output: {
      // Production optimizations
      minify: isProd,
      target: 'web',
      distPath: {
        root: ssmcpEdition ? 'dist-ssmcp' : 'dist',
      },
      ...(ssmcpEdition ? { assetPrefix: '/ssmcp-assets/' } : {}),
      // Rely on Rsbuild default legalComments ("linked" → per-chunk *.LICENSE.txt) in all modes.
      // Do not set "none" in production: that strips minifier-preserved third-party notices and
      // extracted license files, which some distributions require for open-source compliance.
    },
    performance: {
      // Remove console in production
      removeConsole: isProd ? ['log'] : false,
      buildCache: false,
    },
    tools: {
      rspack: {
        plugins: ssmcpEdition
          ? []
          : [
              tanstackRouter({
                target: 'react',
                // Keep colocated tests out of the generated route tree.
                routeFileIgnorePattern: '\\.test\\.',
                // Dev: avoid per-route async chunks (reduces white flash on navigation + faster HMR feedback).
                // Prod: keep route-based code splitting.
                autoCodeSplitting: isProd,
              }),
            ],
      },
    },
  }
})
