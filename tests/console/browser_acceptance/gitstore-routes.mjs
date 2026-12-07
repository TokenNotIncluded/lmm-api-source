// SPDX-License-Identifier: AGPL-3.0-or-later
const read = ['GET', 'HEAD']
const exact = new Map([
  ['/api/gitstore/config', read],
  ['/api/gitstore/products', [...read, 'POST']],
  ['/api/gitstore/files', ['POST']],
  ['/api/gitstore/redeem', ['POST']],
  ['/api/gitstore/orders', [...read, 'POST']],
  ['/api/gitstore/orders/lookup', read],
  ['/api/git-store/merchant/payment', [...read, 'PUT']],
  ['/api/git-store/payment/epay/notify', [...read, 'POST']],
])
export function isGitStorePath(path) {
  return /^\/api\/(?:gitstore|git-store)(?:\/|$)/.test(path)
}
export function gitStoreRouteMethods(path) {
  if (exact.has(path)) return exact.get(path)
  if (/^\/api\/gitstore\/products\/[0-9a-f]{64}$/.test(path)) return read
  if (/^\/api\/gitstore\/products\/[0-9a-f]{64}\/(?:stock|vouchers)$/.test(path)) return ['POST']
  if (/^\/api\/gitstore\/products\/[0-9a-f]{64}\/quote$/.test(path)) return read
  if (/^\/api\/gitstore\/orders\/[0-9a-f]{64}\/retry$/.test(path)) return ['POST']
  if (/^\/api\/gitstore\/orders\/[0-9a-f]{64}(?:\/files\/[0-9a-f]{64})?$/.test(path)) return read
  return null
}
