/*
Copyright (C) 2023-2026 QuantumNous

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as
published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.

This program is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
GNU Affero General Public License for more details.

You should have received a copy of the GNU Affero General Public License
along with this program. If not, see <https://www.gnu.org/licenses/>.

For commercial licensing, please contact support@quantumnous.com
*/
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { describe, test } from 'node:test'

import createConfig from '../../../rsbuild.config'

const productionEntry = readFileSync(
  new URL('../../../src/main.tsx', import.meta.url),
  'utf8'
)

describe('persona debug production boundary', () => {
  for (const mode of ['development', 'production']) {
    for (const edition of ['full', 'ssmcp']) {
      for (const flag of ['0', '1']) {
        test(`${mode} ${edition} debug=${flag} selects the isolated entry`, () => {
          const previousEdition = process.env.LMM_WEB_EDITION
          const previousFlag = process.env.LMM_ENABLE_PERSONA_DEBUG
          try {
            process.env.LMM_WEB_EDITION = edition
            process.env.LMM_ENABLE_PERSONA_DEBUG = flag
            const config = createConfig({
              env: mode,
              envMode: mode,
              command: mode === 'production' ? 'build' : 'dev',
            })
            const debug =
              mode === 'development' && edition === 'full' && flag === '1'
            assert.equal(
              config.source?.define?.__LMM_PERSONA_DEBUG__,
              JSON.stringify(debug)
            )
            assert.deepEqual(config.source?.entry, {
              index:
                edition === 'ssmcp'
                  ? './src/ssmcp-main.tsx'
                  : debug
                    ? './src/debug-main.tsx'
                    : './src/main.tsx',
            })
            if (debug) {
              assert.equal(config.server?.host, '127.0.0.1')
              assert.deepEqual(config.server?.proxy, {})
              assert.equal(config.dev?.lazyCompilation, false)
            } else {
              assert.ok(
                config.server?.proxy &&
                  Object.keys(config.server.proxy).includes('/api')
              )
            }
          } finally {
            if (previousEdition === undefined) {
              delete process.env.LMM_WEB_EDITION
            } else {
              process.env.LMM_WEB_EDITION = previousEdition
            }
            if (previousFlag === undefined) {
              delete process.env.LMM_ENABLE_PERSONA_DEBUG
            } else {
              process.env.LMM_ENABLE_PERSONA_DEBUG = previousFlag
            }
          }
        })
      }
    }
  }

  test('keeps fixture installation out of the normal application entry', () => {
    assert.doesNotMatch(productionEntry, /persona-runtime|persona-debug/)
  })
})
