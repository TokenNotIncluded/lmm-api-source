/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { z } from 'zod'

export const discoveryPath = '/.well-known/oauth-protected-resource/mcp'

const relayMetadata = z.object({
  resource: z.string().url(),
  authorization_servers: z.array(z.string().url()).nonempty(),
})

export function isLocalRelayMetadata(value: unknown, origin: string): boolean {
  const metadata = relayMetadata.safeParse(value)
  if (!metadata.success) return false
  const endpoint = new URL('/mcp', origin)
  return (
    metadata.data.resource === endpoint.href &&
    metadata.data.authorization_servers.every(
      (issuer) => new URL(issuer).origin === endpoint.origin
    )
  )
}
