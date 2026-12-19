/* Copyright (C) 2026 LIghtJUNction; SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type SetStateAction,
} from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import { Field, FieldLabel } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Markdown } from '@/components/ui/markdown'
import { refreshCurrentAccount } from '@/features/onboarding/use-auth-user-refresh'
import { useAuthStore } from '@/stores/auth-store'

import { storeGuestApi } from './access-api'
import { STORE_ACCESS_COPY as accessCopy } from './access-copy'
import {
  storeAccessSupported,
  storeCheckoutRecoverySupported,
  storeTermsSupported,
  storeVisibility,
  storePurchaseLoginRequired,
} from './access-types'
import { StoreProductDetailTraffic } from './analytics-traffic'
import { StoreAPIError, storeApi } from './api'
import { catalogueApi } from './catalogue-api'
import { StoreCatalogueTags } from './catalogue-tags'
import type { StoreCatalogueProduct } from './catalogue-types'
import {
  storeCheckoutReturnUrl,
  type StoreCheckoutActor,
} from './checkout-intent'
import { useStoreCheckoutRecovery } from './checkout-recovery'
import { StoreCollectionActions } from './collection-actions'
import { STORE_FIXED_CONTENT_COPY as fixedCopy } from './delivery-template'
import { StoreGuestEmailVerification } from './guest-email'
import { rememberStoreGuestOrder } from './guest-order-storage'
import { useStoreGuestSession, useStoreGuestDisclaimer } from './guest-session'
import { StoreMerchantIdentity } from './merchant-identity'
import { StoreMerchantTermsAcceptance } from './merchant-terms'
import { StoreNativeProduct } from './native-projection'
import {
  storeProductGalleryImages,
  storeProductHeaderImage,
} from './product-media'
import { StoreProductSocialActions } from './product-social-actions'
import {
  STORE_PURCHASE_LIMIT_COPY as purchaseCopy,
  storeCheckoutCapacity,
  storeClampQuantity,
  storeQuantity,
} from './quantity'
import { StoreQuantityControl } from './quantity-control'
import {
  StoreAmount,
  StoreAuthenticationLoading,
  StoreAuthGate,
  StoreBadges,
  StoreError,
  StoreLoading,
} from './shared'
import { currentStoreViewer, useStoreViewer } from './store-viewer'
import { StoreContactButton } from './support-contact'
import { STORE_TEST_MODE_COPY as testCopy } from './test-mode-copy'
import { useStoreTrafficPage } from './traffic-page'
import type {
  StoreCheckoutResult,
  StorePaymentSession,
  StorePaymentMethod,
} from './types'
import { useStoreGuestEmailVerification } from './use-store-guest-email'
import { useStoreMerchantTerms } from './use-store-merchant-terms'
import {
  paymentLabel,
  continueStorePayment,
  safeStoreUrl,
  storeTotal,
  isStoreEmail,
} from './utils'
import {
  enabledStoreVariants,
  initialStoreVariant,
  selectedStoreVariant,
  storeVariantCapacity,
  storeVariantUnlimitedSupply,
  storeVariantPrice,
} from './variant-utils'
import { isWalletProduct, WALLET_PRODUCT_ID } from './wallet-product'
import { StoreWalletProduct } from './wallet-product-page'

export function StoreProductPage({
  id,
  ownerPreview = false,
  initialVariantId,
  initialQuantity = 1,
  cartItemId,
}: {
  id: string
  ownerPreview?: boolean
  initialVariantId?: string
  initialQuantity?: number
  cartItemId?: string
}) {
  const { t } = useTranslation()
  const user = useAuthStore((state) => state.auth.user)
  const viewer = useStoreViewer()
  const trafficPage = useStoreTrafficPage()
  const validId = /^[a-zA-Z0-9-]{1,64}$/.test(id)
  const query = useQuery({
    queryKey: ownerPreview
      ? ['store', 'product-preview', viewer, id]
      : ['store', 'product', viewer, id],
    queryFn: ({ signal }) => {
      if (currentStoreViewer() !== viewer) throw new Error('Product not found')
      return ownerPreview
        ? storeApi.previewProduct(id, signal)
        : catalogueApi.product(id, signal)
    },
    enabled: validId && (!ownerPreview || !!user),
    retry: false,
  })
  if (ownerPreview && !user) return <StoreAuthGate>{null}</StoreAuthGate>
  if (!validId) return <StoreError error={new Error('Product not found')} />
  if (query.isPending) return <StoreLoading />
  if (!query.data) {
    return (
      <StoreError
        error={query.error || new Error('Product not found')}
        retry={() => void query.refetch()}
      />
    )
  }
  const product: StoreCatalogueProduct = query.data
  if (ownerPreview && product.seller_id !== user?.id) {
    return <StoreError error={new Error('Product not found')} />
  }
  if (id === WALLET_PRODUCT_ID || product.record_kind === 'wallet_topup') {
    if (
      ownerPreview ||
      !isWalletProduct(product) ||
      product.status !== 'published'
    ) {
      return <StoreError error={new Error('Product not found')} />
    }
    return <StoreWalletProduct product={product} />
  }
  const headerImage = storeProductHeaderImage(product.image_urls || [])
  const galleryImages = storeProductGalleryImages(product.image_urls || [])
  return (
    <div className='space-y-5'>
      {!ownerPreview && query.isSuccess && (
        <StoreProductDetailTraffic page={trafficPage} product={product} />
      )}
      {ownerPreview && (
        <p className='rounded-lg border p-4 text-sm'>
          {t(testCopy.previewHelp)}
        </p>
      )}
      <a
        href='/store'
        className='text-muted-foreground text-sm hover:underline'
      >
        {t('Back to store')}
      </a>
      <div className='grid items-start gap-7 lg:grid-cols-[minmax(0,1fr)_22rem]'>
        <section className='min-w-0 space-y-5'>
          <div className='space-y-3'>
            <StoreBadges product={product} />
            <StoreCatalogueTags product={product} />
            <h1 className='console-page-title text-2xl font-bold'>
              {product.title}
            </h1>
            <StoreMerchantIdentity
              seller={product.seller}
              sellerId={product.seller_id}
            />
            <StoreProductSocialActions product={product} />
            {!ownerPreview && product.seller_id !== user?.id && (
              <StoreContactButton productId={product.id} />
            )}
          </div>
          {headerImage && (
            <img
              src={headerImage}
              alt={product.title}
              data-store-media-role='header'
              referrerPolicy='no-referrer'
              className='aspect-[16/9] w-full rounded-lg border object-cover'
            />
          )}
          {galleryImages.length > 0 && (
            <div className='grid gap-3 sm:grid-cols-2'>
              {galleryImages.map((image, index) => (
                <img
                  key={`${image}-${index}`}
                  src={image}
                  alt={product.title}
                  loading='lazy'
                  referrerPolicy='no-referrer'
                  className='aspect-[16/9] w-full rounded-lg border object-contain'
                />
              ))}
            </div>
          )}
          <Markdown className='min-w-0'>{product.description}</Markdown>
          {product.contact && (
            <div className='space-y-1 border-t pt-4'>
              <h2 className='text-sm font-semibold'>{t('Seller contact')}</h2>
              <p className='text-muted-foreground text-sm break-words whitespace-pre-wrap'>
                {product.contact}
              </p>
            </div>
          )}
          {product.links?.length > 0 && (
            <div className='space-y-3 border-t pt-4'>
              <h2 className='text-sm font-semibold'>{t('Product links')}</h2>
              {product.links.map((link, index) => {
                const href = safeStoreUrl(link.url)
                return (
                  href && (
                    <a
                      key={index}
                      href={href}
                      target='_blank'
                      rel='noopener noreferrer'
                      className='hover:bg-muted block space-y-1 rounded-md p-2'
                    >
                      <strong className='text-sm underline underline-offset-4'>
                        {link.title || href}
                      </strong>
                      <p className='text-muted-foreground text-xs'>
                        {link.description}
                      </p>
                    </a>
                  )
                )
              })}
            </div>
          )}
        </section>
        <StoreCheckout
          key={`${product.id}-${viewer}-${initialVariantId || ''}-${initialQuantity}-${cartItemId || ''}`}
          product={product}
          ownerPreview={ownerPreview}
          initialVariantId={initialVariantId}
          initialQuantity={initialQuantity}
          cartItemId={cartItemId}
        />
      </div>
    </div>
  )
}

type StoreCheckoutProps = {
  product: StoreCatalogueProduct
  ownerPreview?: boolean
  initialVariantId?: string
  initialQuantity?: number
  cartItemId?: string
}

export function StoreCheckout(props: StoreCheckoutProps) {
  const user = useAuthStore((state) => state.auth.user)
  const sessionId = useAuthStore((state) => state.auth.session?.sid)
  const bootstrapState = useAuthStore((state) => state.auth.bootstrapState)
  // Wallet credit is quoted by Core. Never fall through to the merchant
  // checkout, even if a stale client passes a balance method with the SKU.
  if (
    props.product.id === WALLET_PRODUCT_ID ||
    props.product.record_kind === 'wallet_topup'
  ) {
    return (
      <StoreError
        error={
          new Error('This product or payment method is currently unavailable.')
        }
      />
    )
  }
  if (props.product.record_kind === 'native') {
    return <StoreNativeProduct product={props.product} />
  }
  if (!user && bootstrapState !== 'complete') {
    return <StoreAuthenticationLoading />
  }
  return (
    <ResolvedStoreCheckout
      key={`${props.product.id}:${props.product.seller_id}:${user?.id ?? 'anonymous'}:${sessionId}:${props.ownerPreview === true}`}
      {...props}
    />
  )
}

function ResolvedStoreCheckout({
  product: initialProduct,
  ownerPreview = false,
  initialVariantId,
  initialQuantity = 1,
  cartItemId,
}: StoreCheckoutProps) {
  const { t } = useTranslation()
  const user = useAuthStore((state) => state.auth.user)
  const client = useQueryClient()
  const config = useQuery({
    queryKey: ['store', 'config'],
    queryFn: storeApi.config,
    retry: false,
  })
  const accessSupported = storeAccessSupported(config.data)
  const recoverySupported = storeCheckoutRecoverySupported(config.data)
  const termsSupported = storeTermsSupported(config.data)
  const guestAllowed =
    accessSupported &&
    !user &&
    storeVisibility(initialProduct) === 'public' &&
    !storePurchaseLoginRequired(initialProduct) &&
    !initialProduct.pickup_login_required
  const guest = useStoreGuestSession(guestAllowed)
  const [guestDetail, setGuestDetail] = useState<{
    actor: string
    product: StoreCatalogueProduct
  } | null>(null)
  const [guestDetailError, setGuestDetailError] = useState<unknown>(null)
  const [guestDetailRevision, setGuestDetailRevision] = useState(0)
  const [guestSource, setGuestSource] = useState({
    session: guest.session,
    product: initialProduct,
    revision: guestDetailRevision,
  })
  if (
    guestSource.session !== guest.session ||
    guestSource.product !== initialProduct ||
    guestSource.revision !== guestDetailRevision
  ) {
    setGuestSource({
      session: guest.session,
      product: initialProduct,
      revision: guestDetailRevision,
    })
    setGuestDetail(null)
    setGuestDetailError(null)
  }
  useEffect(() => {
    if (!guest.session) return
    const captured = guest.session
    const controller = new AbortController()
    void storeGuestApi
      .product(captured.token, initialProduct.id, controller.signal)
      .then((fresh) => {
        if (!controller.signal.aborted && !useAuthStore.getState().auth.user) {
          setGuestDetail({ actor: captured.guest_id, product: fresh })
        }
      })
      .catch((issue) => {
        if (!controller.signal.aborted) setGuestDetailError(issue)
      })
    return () => controller.abort()
  }, [guest.session, initialProduct, guestDetailRevision])
  const product =
    guest.session && guestDetail?.actor === guest.session.guest_id
      ? guestDetail.product
      : initialProduct
  const [error, setError] = useState<unknown>(null)
  const onOrderAccepted = useCallback(
    (orderId: string, actor: StoreCheckoutActor) => {
      if (actor.kind !== 'guest') return
      try {
        rememberStoreGuestOrder(actor.guestId, orderId)
      } catch {
        setError(new Error(accessCopy.orderReceiptFailed))
      }
    },
    []
  )
  const recovery = useStoreCheckoutRecovery({
    productId: product.id,
    supported: recoverySupported,
    termsSupported,
    userId: user?.id,
    guest: guest.session,
    onOrderAccepted,
  })
  const guestDisclaimer = useStoreGuestDisclaimer(guest.session?.token)
  const memberDisclaimer = useQuery({
    queryKey: ['store', 'disclaimer', user?.id],
    queryFn: storeApi.disclaimer,
    enabled: !guestAllowed,
    retry: false,
  })
  const disclaimer = guestAllowed ? guestDisclaimer : memberDisclaimer
  const sellerTerms = useStoreMerchantTerms(
    product.id,
    termsSupported,
    user?.id,
    guest.session?.token
  )
  const [quantity, setQuantity] = useState(() =>
    String(
      Number.isSafeInteger(initialQuantity) && initialQuantity > 0
        ? initialQuantity
        : 1
    )
  )
  // A deep link names a specific SKU. Only an unspecified SKU may default.
  const [variantId, setVariantId] = useState(
    () => initialVariantId || initialStoreVariant(product)
  )
  const selectedVariant = selectedStoreVariant(product, variantId)
  const variantCapacity = storeVariantCapacity(product, variantId)
  const unlimitedSupply = storeVariantUnlimitedSupply(product, variantId)
  const unitPrice = storeVariantPrice(product, variantId)
  const [method, setMethod] = useState<StorePaymentMethod | ''>('')
  const [code, setCode] = useState('')
  const [email, setEmail] = useState('')
  const guestEmail = useStoreGuestEmailVerification(
    guest.session?.token,
    email.trim()
  )
  const [open, setOpen] = useState(false)
  const [acknowledged, setAcknowledged] = useState(false)
  const [read, setRead] = useState(false)
  const [busy, setBusy] = useState(false)
  const [payment, setPayment] = useState<StorePaymentSession | null>(null)
  const actorScope = user ? `account:${user.id}` : guest.actorScope
  const [resultActor, setResultActor] = useState('')
  const [savedResult, setSavedResult] = useState<StoreCheckoutResult | null>(
    null
  )
  const result = resultActor === actorScope ? savedResult : null
  function setResult(value: SetStateAction<StoreCheckoutResult | null>) {
    setResultActor(actorScope)
    setSavedResult(value)
  }
  const [draftActor, setDraftActor] = useState(actorScope)
  if (draftActor !== actorScope) {
    setDraftActor(actorScope)
    setSavedResult(null)
    setPayment(null)
    setCode('')
    setEmail('')
    setError(null)
  }
  const [recoveredSource, setRecoveredSource] = useState(recovery.order)
  if (recoveredSource !== recovery.order) {
    setRecoveredSource(recovery.order)
    if (recovery.order) {
      setOpen(false)
      setResultActor(actorScope)
      setSavedResult({ order: recovery.order, created: false })
      setGuestDetailRevision((current) => current + 1)
    }
  }
  useEffect(() => {
    if (recovery.order) {
      if (
        recovery.order.status === 'paid' &&
        user?.id === recovery.order.buyer_id &&
        useAuthStore.getState().auth.user?.id === user.id
      ) {
        void refreshCurrentAccount()
        void client.invalidateQueries({
          queryKey: ['store', 'payments', user.id],
        })
      }
    }
  }, [recovery.order, actorScope, user?.id, client, guest.session])
  const recoveryActionRef = useRef(false)
  const [recoveryAction, setRecoveryAction] = useState<
    'check' | 'retry' | null
  >(null)
  const recoveryBusy = busy || recovery.loading || config.isPending
  const settled =
    recovery.record?.state === 'known' && !!recovery.record.orderId
  const [disclaimerVersion, setDisclaimerVersion] = useState(
    disclaimer.data?.version
  )
  if (disclaimerVersion !== disclaimer.data?.version) {
    setDisclaimerVersion(disclaimer.data?.version)
    setRead(false)
    setAcknowledged(false)
  }
  const count = storeQuantity(quantity)
  const availablePaymentMethods = product.payment_methods || []
  const paymentMethods = guestAllowed
    ? availablePaymentMethods.filter((item) => item !== 'balance')
    : availablePaymentMethods
  const actualMethod =
    paymentMethods.find((item) => item === method) ?? paymentMethods[0] ?? ''
  const capacity = storeCheckoutCapacity(
    {
      ...product,
      available_stock: unlimitedSupply
        ? (selectedVariant?.inventory_available ?? product.available_stock)
        : variantCapacity,
      unlimited_supply: unlimitedSupply,
      price_quota: unitPrice ?? 0,
    },
    actualMethod
  )
  const [quantityCapacity, setQuantityCapacity] = useState<number>()
  if (quantityCapacity !== capacity) {
    setQuantityCapacity(capacity)
    setQuantity((current) => storeClampQuantity(current, capacity))
  }
  let total: number | undefined
  try {
    if (count !== undefined && unitPrice !== undefined) {
      total = storeTotal(unitPrice, count)
    }
  } catch {
    /* invalid input remains disabled */
  }
  const disclaimerNeeded = !product.official && !disclaimer.data?.accepted
  const mailAvailable = guestAllowed || config.data?.store_pickup_mail_supported !== false
  const mailUnavailable = product.email_pickup_link && !mailAvailable
  const pickupEmail = mailAvailable ? email.trim() : ''
  const codeValid =
    code.length >= 8 && new TextEncoder().encode(code).length <= 72
  const emailValid = isStoreEmail(pickupEmail)
  const valid =
    product.record_kind !== 'native' &&
    (!!user || (!!guestAllowed && !!guest.session && !guest.loading)) &&
    (!initialVariantId || !!selectedVariant) &&
    (!guestAllowed ||
      (actualMethod !== 'balance' && guestEmail.ready && !!guestDetail)) &&
    total !== undefined &&
    total > 0 &&
    count !== undefined &&
    count <= capacity &&
    !product.trading_paused &&
    (storeVisibility(product) === 'private'
      ? product.seller_id === user?.id &&
        ['draft', 'pending', 'published'].includes(product.status)
      : product.status === 'published') &&
    !!actualMethod &&
    (code ? codeValid : !product.pickup_code_required) &&
    (pickupEmail ? emailValid : !product.email_pickup_link)
  async function refreshInventory() {
    const shelves = [
      'product', 'product-preview', 'catalogue-products', 'catalogue-product',
      'relay-product', 'relay-catalogue',
    ]
    await Promise.all([
      client.invalidateQueries({ queryKey: ['store', 'orders', user?.id] }),
      ...shelves.map((key) =>
        client.invalidateQueries({ queryKey: ['store', key] })
      ),
    ])
  }
  async function checkout(accept = false, retry = false) {
    const checkoutCount = retry ? recovery.record?.selection.quantity : count
    if (
      (!retry && (!valid || !config.data || recovery.record)) ||
      recoveryBusy ||
      recoveryActionRef.current ||
      (!user && !guest.session) ||
      checkoutCount === undefined
    ) {
      return
    }
    recoveryActionRef.current = true
    if (retry) setRecoveryAction('retry')
    setBusy(true)
    setError(null)
    try {
      if (
        (disclaimerNeeded || (termsSupported && !sellerTerms.ready)) &&
        !accept &&
        !retry
      ) {
        setOpen(true)
        return
      }
      if (termsSupported && !sellerTerms.ready && !retry) return
      const version = disclaimer.data?.version
      if (disclaimerNeeded && !retry) {
        if (!version || !acknowledged || !read) return
        if (guest.session) {
          await storeGuestApi.acceptDisclaimer(guest.session.token, version)
          guestDisclaimer.accepted()
        } else {
          const auth = useAuthStore.getState().auth
          if (auth.user?.id !== user?.id) return
          await storeApi.acceptDisclaimer(version, {
            userId: user?.id,
            sessionId: auth.session?.sid,
          })
        }
        if (user) {
          client.setQueryData(['store', 'disclaimer', user?.id], {
            ...disclaimer.data,
            accepted: true,
          })
        }
        setOpen(false)
      }
      const body = {
        product_id: product.id,
        variant_id: variantId,
        quantity: checkoutCount,
        payment_method: actualMethod as StorePaymentMethod,

        ...(termsSupported && sellerTerms.terms
          ? {
              seller_terms_version: sellerTerms.terms.version,
              accept_seller_terms: sellerTerms.accepted,
            }
          : {}),
        ...(!product.official && version
          ? { disclaimer_version: version }
          : {}),
        ...(code ? { pickup_code: code } : {}),
        ...(pickupEmail ? { pickup_email: pickupEmail } : {}),
      }
      const created = await recovery.submit(
        {
          productId: product.id,
          variantId,
          quantity: checkoutCount,

          ...(cartItemId ? { cartItemId } : {}),
          ...(ownerPreview ? { ownerPreview: true } : {}),
        },
        body,
        retry
      )
      if (!created) return
      setOpen(false)
      setResult(created)
      if (guest.session) {
        rememberStoreGuestOrder(guest.session.guest_id, created.order.id)
      }
      setCode('')
      setEmail('')
      await refreshInventory()
    } catch (issue) {
      setError(issue)
      if (
        termsSupported &&
        issue instanceof StoreAPIError &&
        issue.code?.includes('TERMS')
      ) {
        sellerTerms.setAccepted(false)
        await sellerTerms.refresh()
      }
    } finally {
      recoveryActionRef.current = false
      setRecoveryAction(null)
      setBusy(false)
    }
  }
  async function checkOrder() {
    if (recoveryBusy || recoveryActionRef.current) return
    recoveryActionRef.current = true
    setRecoveryAction('check')
    setBusy(true)
    setError(null)
    try {
      await recovery.recover()
    } catch (issue) {
      setError(issue)
    } finally {
      recoveryActionRef.current = false
      setRecoveryAction(null)
      setBusy(false)
    }
  }
  const orderApi = { pay: recovery.pay, order: recovery.refreshOrder }
  const resultNeedsPayment =
    result?.order.status === 'pending' &&
    result.order.payment_method !== 'free' &&
    (result.order.price_quota ?? 0) > 0
  async function paymentError(issue: unknown) {
    setError(issue)
    if (
      issue instanceof StoreAPIError &&
      issue.code === 'STORE_PAYMENT_MINIMUM' &&
      issue.orderCancelled === true &&
      issue.orderStatus === 'cancelled' &&
      issue.orderId === result?.order.id
    ) {
      // Only the server can confirm that no payment obligation was issued.
      // A fresh quote must respect the current buyer limits.
      try {
        await recovery.minimumCancellation(issue)
      } catch (failure) {
        setError(failure)
        return
      }
      setResult((current) =>
        current
          ? { ...current, order: { ...current.order, status: 'cancelled' } }
          : current
      )
      setPayment(null)
      setMethod(paymentMethods.includes('balance') ? 'balance' : '')
      void refreshInventory()
      return
    }
    if (!result || result.order.status !== 'pending') return
    // A refusal can cancel the reservation, and a lost response can hide
    // a successful payment. Only read the original order, never resubmit it.
    try {
      const latest = await orderApi.order(result.order.id)
      if (latest.status !== 'pending') {
        setPayment(null)
        if (latest.status === 'paid') setError(null)
        void refreshInventory()
      }
    } catch {
      // Leave the original error and recovery record intact.
    }
  }
  if (product.record_kind === 'native') {
    return <StoreNativeProduct product={product} />
  }
  return (
    <aside className='bg-card space-y-4 rounded-xl border p-4 sm:p-5 lg:sticky lg:top-24'>
      <div className='space-y-1'>
        <div className='text-2xl font-semibold tabular-nums'>
          {(result?.order.unit_price_quota ?? unitPrice) === undefined ? (
            '—'
          ) : (
            <StoreAmount quota={result?.order.unit_price_quota ?? unitPrice} />
          )}
        </div>
        <p className='text-muted-foreground text-xs'>
          {t('Unit price')} ·{' '}
          {variantCapacity === Infinity
            ? t(fixedCopy.unlimited)
            : t('Stock: {{count}}', {
                count: variantCapacity,
              })}
        </p>
      </div>
      <StoreError
        error={
          recovery.record && !result
            ? guestDetailError
            : error || recovery.error || guestDetailError
        }
      />
      {!config.data && (
        <StoreError error={config.error} retry={() => void config.refetch()} />
      )}
      {recovery.record && !result && (
        <div className='bg-muted/30 space-y-3 rounded-lg border p-4'>
          <p
            role='status'
            className='text-muted-foreground text-sm leading-relaxed'
          >
            {t(
              recoveryAction === 'retry'
                ? 'Retrying...'
                : recoveryAction === 'check' || recovery.loading
                  ? 'Checking…'
                  : recovery.absent
                    ? accessCopy.orderAbsent
                    : accessCopy.orderUnknown
            )}
          </p>
          <StoreError error={error || recovery.error} />
          <div className='flex flex-wrap gap-2'>
            {(recoverySupported || recovery.record.orderId) && (
              <Button
                size='sm'
                variant={recovery.absent ? 'outline' : 'default'}
                disabled={recoveryBusy}
                onClick={() => void checkOrder()}
              >
                {t(accessCopy.orderCheck)}
              </Button>
            )}
            {recovery.record.state === 'unknown' && (
              <Button
                size='sm'
                variant={
                  recovery.absent || !recoverySupported ? 'default' : 'outline'
                }
                disabled={recoveryBusy}
                onClick={() => void checkout(false, true)}
              >
                {t(accessCopy.orderRetry)}
              </Button>
            )}
          </div>
        </div>
      )}
      {guestAllowed && (
        <StoreError error={guest.error} retry={() => void guest.retry()} />
      )}
      {(product.trading_paused || mailUnavailable) && (
        <p className='text-muted-foreground text-sm'>
          {t('This product or payment method is currently unavailable.')}
        </p>
      )}
      {result ? (
        <div className='space-y-3 border-t pt-4'>
          <h2 className='font-semibold'>
            {t(
              result.order.status === 'paid'
                ? 'Order paid'
                : result.order.status === 'pending'
                  ? 'Order created'
                  : result.order.status
            )}
          </h2>
          <p className='text-muted-foreground text-sm'>
            {result.order.variant_name || t('Historic/default variant')}
          </p>
          <dl className='space-y-2 text-sm'>
            <div className='flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1'>
              <dt className='text-muted-foreground'>{t('Quantity')}</dt>
              <dd className='tabular-nums'>{result.order.quantity}</dd>
            </div>
            <div className='flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1'>
              <dt className='text-muted-foreground'>{t('Total')}</dt>
              <dd className='font-medium'>
                <StoreAmount quota={result.order.price_quota} />
              </dd>
            </div>
          </dl>
          <p className='text-muted-foreground text-xs break-all'>
            {result.order.trade_no}
          </p>
          {resultNeedsPayment && !payment && (
            <Button
              className='w-full'
              disabled={busy}
              onClick={() => {
                setBusy(true)
                void orderApi
                  .pay(result.order.id)
                  .then(async (session) => {
                    setPayment(session)
                    if (session.status !== 'pending') {
                      const full = await orderApi.order(result.order.id)
                      setResult({ order: full, created: false })
                    }
                  })
                  .catch(paymentError)
                  .finally(() => setBusy(false))
              }}
            >
              {t(
                result.order.payment_method === 'balance'
                  ? 'Pay with balance'
                  : 'Prepare payment'
              )}
            </Button>
          )}
          {resultNeedsPayment && payment?.status === 'pending' && (
            <div className='space-y-3'>
              <p className='text-sm'>
                {t('Actual payment')}:{' '}
                <strong>
                  {payment.amount} {payment.currency}
                </strong>
              </p>
              <Button
                className='w-full'
                disabled={busy}
                onClick={() => {
                  if (busy) return
                  setBusy(true)
                  setError(null)
                  void orderApi
                    .pay(result.order.id, payment.currency)
                    .then(async (current) => {
                      setPayment(current.status === 'pending' ? current : null)
                      if (current.status !== 'pending') {
                        const authoritative = await orderApi.order(
                          result.order.id
                        )
                        setResult((previous) =>
                          previous
                            ? { ...previous, order: authoritative }
                            : previous
                        )
                        await client.invalidateQueries({
                          queryKey: ['store', 'orders', user?.id],
                        })
                        return
                      }
                      // Revalidate the frozen session before leaving; changed quotes need another click.
                      if (
                        current.amount_minor !== payment.amount_minor ||
                        current.currency !== payment.currency
                      ) {
                        return
                      }
                      continueStorePayment(current)
                    })
                    .catch(paymentError)
                    .finally(() => setBusy(false))
                }}
              >
                {t('Continue to payment')}
              </Button>
            </div>
          )}
          {settled && (
            <div className='flex flex-wrap gap-2'>
              <Button
                variant='outline'
                disabled={recoveryBusy}
                onClick={() => {
                  setBusy(true)
                  void recovery
                    .clear(true)
                    .then(() => {
                      setResult(null)
                      setPayment(null)
                      sellerTerms.setAccepted(false)
                    })
                    .catch(setError)
                    .finally(() => setBusy(false))
                }}
              >
                {t(accessCopy.buyAgain)}
              </Button>
              <Button
                variant='ghost'
                disabled={recoveryBusy}
                onClick={() => {
                  setBusy(true)
                  void recovery
                    .clear(false)
                    .then(() => {
                      setResult(null)
                      setPayment(null)
                    })
                    .catch(setError)
                    .finally(() => setBusy(false))
                }}
              >
                {t(accessCopy.orderClearCompleted)}
              </Button>
            </div>
          )}
          <Button
            variant='outline'
            className='w-full'
            render={<a href='/store/orders' />}
          >
            {t('View order and collect items')}
          </Button>
        </div>
      ) : (
        <>
          <fieldset className='space-y-2'>
            <legend className='text-sm font-medium'>
              {t('Product variant')}
            </legend>
            {!enabledStoreVariants(product).length && (
              <p className='text-muted-foreground text-sm'>
                {t('No variants are currently available.')}
              </p>
            )}
            {enabledStoreVariants(product).map((variant) => (
              <label
                key={variant.id}
                className='has-[:checked]:border-primary flex items-start gap-2 rounded-md border p-3 text-sm'
              >
                <input
                  type='radio'
                  name='store-variant'
                  value={variant.id}
                  checked={variantId === variant.id}
                  onChange={() => setVariantId(variant.id)}
                  disabled={
                    variant.trading_paused ||
                    storeVariantCapacity(product, variant.id) <= 0
                  }
                />
                <span className='min-w-0 flex-1 break-words'>
                  {variant.name || t('Default variant')}
                  <span className='text-muted-foreground block text-xs'>
                    {variant.unlimited_supply && product.sale_limit == null
                      ? t(fixedCopy.unlimited)
                      : t('Available to buy: {{count}}', {
                          count: storeVariantCapacity(product, variant.id),
                        })}
                  </span>
                </span>
                <StoreAmount quota={variant.price_quota} />
              </label>
            ))}
            {!selectedVariant && enabledStoreVariants(product).length > 0 && (
              <p className='text-muted-foreground text-xs'>
                {t('Choose a variant before ordering.')}
              </p>
            )}
          </fieldset>
          <StoreQuantityControl
            value={quantity}
            max={capacity}
            disabled={busy || capacity <= 0 || product.trading_paused}
            onChange={setQuantity}
          />
          <StoreCollectionActions
            product={product}
            variantId={variantId}
            quantity={count || 1}
            socialActions={false}
          />
          {product.max_quantity_per_order != null && (
            <p className='text-muted-foreground text-xs'>
              {t(purchaseCopy.orderSummary, {
                count: product.max_quantity_per_order,
              })}
            </p>
          )}
          {product.buyer_purchase_remaining != null && (
            <p className='text-muted-foreground text-xs'>
              {t(purchaseCopy.buyerSummary, {
                count: product.buyer_purchase_remaining,
              })}
            </p>
          )}
          <fieldset className='space-y-2'>
            <legend className='mb-2 text-sm font-medium'>
              {t('Payment method')}
            </legend>
            {paymentMethods.map((item) => (
              <label
                key={item}
                className='has-[:checked]:border-primary flex cursor-pointer items-center gap-2 rounded-md border p-3 text-sm'
              >
                <input
                  type='radio'
                  name='store-payment'
                  value={item}
                  checked={actualMethod === item}
                  onChange={() => setMethod(item)}
                />
                {t(paymentLabel(item))}
              </label>
            ))}
            {!paymentMethods.length && (
              <p className='text-muted-foreground text-sm'>
                {t('This seller has no available payment method.')}
              </p>
            )}
          </fieldset>
          <div className='space-y-2'>
            <div className='flex items-center justify-between gap-2'>
              <Label htmlFor='store-pickup-code'>{t('Pickup code')}</Label>
              <span className='text-muted-foreground text-xs'>
                {product.pickup_code_required
                  ? t('Required field', { defaultValue: t('Required') })
                  : t('Optional')}
              </span>
            </div>
            <Input
              id='store-pickup-code'
              className='h-11'
              type='password'
              autoComplete='new-password'
              value={code}
              minLength={8}
              maxLength={64}
              required={product.pickup_code_required}
              aria-describedby='store-pickup-code-help'
              aria-invalid={!!code && !codeValid}
              onChange={(event) => setCode(event.target.value)}
            />
            <p
              id='store-pickup-code-help'
              className='text-muted-foreground text-xs'
            >
              {t(
                'If filled in, this code protects collection. Use at least 8 characters and keep it safe.'
              )}
            </p>
            {new TextEncoder().encode(code).length > 72 && (
              <p role='alert' className='text-destructive text-xs'>
                {t('Pickup code is too long. Please shorten it and try again.')}
              </p>
            )}
          </div>
          {mailAvailable && (
            <div className='space-y-2'>
              <div className='flex items-center justify-between gap-2'>
                <Label htmlFor='store-pickup-email'>{t('Pickup email')}</Label>
                <span className='text-muted-foreground text-xs'>
                  {product.email_pickup_link
                    ? t('Required field', { defaultValue: t('Required') })
                    : t('Optional')}
                </span>
              </div>
              <Input
                id='store-pickup-email'
                className='h-11'
                type='email'
                autoComplete='email'
                value={email}
                maxLength={254}
                required={product.email_pickup_link}
                aria-describedby='store-pickup-email-help'
                aria-invalid={!!pickupEmail && !emailValid}
                onChange={(event) => setEmail(event.target.value)}
              />
              <p
                id='store-pickup-email-help'
                className='text-muted-foreground text-xs'
              >
                {t(
                  'If filled in, the pickup link will be sent to this email after payment.'
                )}
              </p>
            </div>
          )}
          {guestAllowed && (
            <StoreGuestEmailVerification
              state={guestEmail}
              email={pickupEmail}
            />
          )}
          {termsSupported && sellerTerms.error && (
            <StoreError
              error={sellerTerms.error}
              retry={() => void sellerTerms.refresh()}
            />
          )}
          <div className='flex justify-between border-t pt-4 text-sm'>
            <span>{t('Total')}</span>
            <strong>
              {total === undefined ? '—' : <StoreAmount quota={total} />}
            </strong>
          </div>
          {user || guestAllowed ? (
            <Button
              className='w-full'
              disabled={
                !valid ||
                !config.data ||
                recoveryBusy ||
                !!recovery.record ||
                (disclaimerNeeded && !disclaimer.data) ||
                (termsSupported &&
                  (!sellerTerms.terms?.configured || sellerTerms.loading))
              }
              onClick={() => void checkout()}
            >
              {t(busy ? 'Creating order...' : 'Place order')}
            </Button>
          ) : (
            <Button
              className='w-full'
              render={
                <a
                  href={`/sign-in?redirect=${encodeURIComponent(storeCheckoutReturnUrl({ productId: product.id, ...(variantId ? { variantId } : {}), quantity: count || 1, ...(cartItemId ? { cartItemId } : {}), ...(ownerPreview ? { ownerPreview: true } : {}) }))}`}
                />
              }
            >
              {t('Sign in to buy')}
            </Button>
          )}
          {(!product.official || termsSupported) && (
            <>
              <Button
                variant='ghost'
                size='sm'
                className='w-full'
                onClick={() => {
                  setOpen(true)
                  setAcknowledged(false)
                  setRead(false)
                }}
              >
                {t(
                  termsSupported
                    ? accessCopy.readTerms
                    : 'Read purchase disclaimer'
                )}
              </Button>
              <StoreError
                error={disclaimer.error}
                retry={() => void disclaimer.refetch()}
              />
            </>
          )}
          <p className='text-muted-foreground text-xs'>
            {t(
              product.pickup_login_required
                ? 'Only the purchasing account can collect this order.'
                : 'Anyone with the pickup link and the pickup code, if set, can collect this order.'
            )}
          </p>
        </>
      )}
      <Dialog open={open && !recovery.record} onOpenChange={setOpen}>
        <DialogContent className='sm:max-w-xl'>
          <DialogTitle>
            {t(
              termsSupported
                ? accessCopy.purchaseTerms
                : 'Non-official product disclaimer'
            )}
          </DialogTitle>
          <StoreError error={error} />
          <DialogDescription>
            {t(
              product.official && termsSupported
                ? accessCopy.termsHelp
                : 'Read the complete disclaimer before your first purchase from an independent seller.'
            )}
          </DialogDescription>
          {!product.official && (
            <div
              tabIndex={0}
              className='max-h-64 overflow-y-auto rounded-md border p-4 text-sm leading-7 whitespace-pre-wrap'
              onScroll={(event) => {
                const node = event.currentTarget
                if (
                  node.scrollTop + node.clientHeight >=
                  node.scrollHeight - 8
                ) {
                  setRead(true)
                }
              }}
              ref={(node) => {
                if (
                  node &&
                  disclaimer.data &&
                  node.scrollHeight <= node.clientHeight + 8 &&
                  !read
                ) {
                  setRead(true)
                }
              }}
            >
              {disclaimer.data?.version === 'merchant-store-v1'
                ? t('Store purchase disclaimer v1')
                : disclaimer.data?.text || t('Loading...')}
            </div>
          )}
          {termsSupported && <StoreMerchantTermsAcceptance {...sellerTerms} />}
          {(user || guest.session) && (disclaimerNeeded || termsSupported) && (
            <>
              {disclaimerNeeded && (
                <Field orientation='horizontal' className='items-start'>
                  <Checkbox
                    id='store-platform-disclaimer-accepted'
                    checked={acknowledged}
                    onCheckedChange={(value) => setAcknowledged(value === true)}
                    disabled={!read || !disclaimer.data}
                  />
                  <FieldLabel htmlFor='store-platform-disclaimer-accepted'>
                    {t('I have carefully read and agree to this disclaimer.')}
                  </FieldLabel>
                </Field>
              )}
              <Button
                disabled={
                  (disclaimerNeeded && (!read || !acknowledged)) ||
                  !valid ||
                  busy ||
                  !sellerTerms.ready
                }
                onClick={() => void checkout(true)}
              >
                {t('Agree and place order')}
              </Button>
            </>
          )}
        </DialogContent>
      </Dialog>
    </aside>
  )
}
