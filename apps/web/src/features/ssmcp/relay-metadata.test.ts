/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import assert from 'node:assert/strict'
import { test } from 'node:test'

import { isLocalRelayMetadata } from './relay-metadata'

for (const origin of ['https://api.lmm.best', 'https://preview.example.test']) {
  test(`accepts this LMM deployment's resource and issuer at ${origin}`, () => {
    assert.equal(
      isLocalRelayMetadata(
        {
          resource: origin + '/mcp',
          authorization_servers: [origin + '/ssmcp/oauth'],
        },
        origin
      ),
      true
    )
  })
}

test('rejects another relay, cross-site issuers, malformed data and empty issuers', () => {
  const origin = 'https://api.lmm.best'
  for (const metadata of [
    {
      resource: 'https://independent.example/mcp',
      authorization_servers: [origin],
    },
    {
      resource: origin + '/mcp',
      authorization_servers: ['https://independent.example'],
    },
    { resource: origin + '/mcp', authorization_servers: [] },
    { resource: origin + '/mcp', authorization_servers: ['not a URL'] },
    '<html>SPA fallback</html>',
    null,
  ]) {
    assert.equal(isLocalRelayMetadata(metadata, origin), false)
  }
})
