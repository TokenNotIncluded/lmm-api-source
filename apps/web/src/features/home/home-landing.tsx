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
import { ArrowUpRight, Check, Copy } from 'lucide-react'
import { useRef, useState, type ReactNode, type Ref } from 'react'

import { LMM_BRAND_NAME, LmmBrandMark } from '@/components/lmm-brand-mark'
import { PROTOCOLS, type Protocol } from '@/features/developers/protocols'
import { RepositoryLink } from '@/features/repositories/repository-link'
import { useApiBaseUrl } from '@/hooks/use-api-base-url'
import { useCopyToClipboard } from '@/hooks/use-copy-to-clipboard'
import type { HeaderNavModules } from '@/lib/header-nav-config'

import './homepage-canvas.css'

type TFunction = {
  (key: string): string
  (key: string, options: Record<string, unknown>): string
}

const homeOrbitUrl = new URL('./assets/motion-orbit.svg', import.meta.url).href

type HomeLandingProps = {
  rootRef: Ref<HTMLElement>
  brandName: string
  navigation: Pick<HeaderNavModules, 'developers' | 'directory'>
  t: TFunction
  primaryAction: ReactNode
  storeAction: ReactNode
  pricingAction: ReactNode
}

function Arrow() {
  return (
    <svg
      viewBox='0 0 24 24'
      fill='none'
      stroke='currentColor'
      strokeWidth='1.5'
      aria-hidden='true'
    >
      <path d='M4 12h16m-6-6 6 6-6 6' />
    </svg>
  )
}

/** Account state and actions stay in ForgeHome. */
export function HomeLanding({
  rootRef,
  brandName,
  navigation,
  t,
  primaryAction,
  storeAction,
  pricingAction,
}: HomeLandingProps) {
  const [protocol, setProtocol] = useState<Protocol | 'base'>('base')
  const { baseUrl, rootUrl, loading } = useApiBaseUrl()
  const { copiedText, copyToClipboard } = useCopyToClipboard({ notify: false })
  const [failure, setFailure] = useState<string | null>(null)
  const addressRef = useRef<HTMLElement>(null)
  const endpoint = PROTOCOLS.find((item) => item.id === protocol)
  const address = endpoint && rootUrl ? rootUrl + endpoint.path : baseUrl
  const copied = !!address && copiedText === address
  const copyLabel = endpoint ? t('Copy URL') : t('Copy Base URL')
  const labels = {
    chat: t('OpenAI'),
    messages: t('Claude'),
    gemini: t('Gemini'),
  }
  const copyAddress = async () => {
    if (!address) return
    const ok = await copyToClipboard(address)
    setFailure(ok ? null : address)
    const field = addressRef.current
    if (!ok && field?.textContent === address) {
      const range = document.createRange()
      range.selectNodeContents(field)
      const selection = window.getSelection()
      selection?.removeAllRanges()
      selection?.addRange(range)
    }
  }
  return (
    <main
      className='lmm-home lmm-home-canvas'
      ref={rootRef}
      data-motion='loading'
      data-poster-direction='cinematic-point-cloud'
    >
      <section
        className='lmm-cinema'
        data-cinema
        aria-label={t('AI community hub')}
      >
        <div className='lmm-cinema-inner' data-cinema-inner>
          <div className='lmm-poster-art' aria-hidden='true'>
            <img
              className='lmm-poster-fallback'
              src={homeOrbitUrl}
              alt=''
              decoding='async'
            />
            <canvas
              data-film
              data-protocol={navigation.developers ? protocol : 'base'}
            />
          </div>
          <button
            className='lmm-motion-toggle'
            type='button'
            data-motion-toggle
            aria-pressed='false'
            aria-label={t('Pause')}
          >
            <span data-pause-icon>
              <svg viewBox='0 0 20 20' aria-hidden='true'>
                <path d='M7 5v10M13 5v10' />
              </svg>
            </span>
            <span data-play-icon hidden>
              <svg viewBox='0 0 20 20' aria-hidden='true'>
                <path d='m7 4 9 6-9 6z' />
              </svg>
            </span>
            <span data-pause-label>{t('Pause')}</span>
            <span data-play-label hidden>
              {t('Resume')}
            </span>
          </button>
          <section
            className='lmm-intro lmm-scene-panel'
            data-cinema-panel='0'
            data-active
            aria-labelledby='lmm-home-title'
          >
            <p className='lmm-home-eyebrow'>
              {brandName === LMM_BRAND_NAME ? (
                <>
                  <LmmBrandMark />
                  Language Model Mesh
                </>
              ) : (
                brandName
              )}
            </p>
            <h1 id='lmm-home-title'>
              {t('One API.')} <span>{t('Many models.')}</span>
            </h1>
            <div className='lmm-intro-actions'>
              {primaryAction}
              {pricingAction}
            </div>
            {navigation.developers && (
              <div className='lmm-endpoints'>
                <div
                  className='lmm-protocols'
                  role='group'
                  aria-label={t('API Endpoints')}
                >
                  {(['base', ...PROTOCOLS.map((item) => item.id)] as const).map(
                    (id) => (
                      <button
                        key={id}
                        type='button'
                        aria-pressed={protocol === id}
                        onClick={() => {
                          setProtocol(id)
                          setFailure(null)
                        }}
                      >
                        {id === 'base' ? t('Base URL') : labels[id]}
                      </button>
                    )
                  )}
                </div>
                <div className='lmm-endpoint-line'>
                  {endpoint && <span className='lmm-method'>POST</span>}
                  <code ref={addressRef} aria-live='polite'>
                    {endpoint && rootUrl ? (
                      <>
                        {rootUrl}
                        <wbr />
                        {endpoint.path}
                      </>
                    ) : (
                      (address ??
                      t(loading ? 'Loading...' : 'API address unavailable'))
                    )}
                  </code>
                  <button
                    type='button'
                    disabled={!address}
                    onClick={() => void copyAddress()}
                    aria-label={copyLabel}
                    title={copyLabel}
                  >
                    {copied ? (
                      <Check aria-hidden='true' />
                    ) : (
                      <Copy aria-hidden='true' />
                    )}
                  </button>
                </div>
                <span role='status' className='sr-only'>
                  {copied ? t('Copied to clipboard') : ''}
                </span>
                {failure && failure === address && (
                  <span role='alert'>{t('Copy failed')}</span>
                )}
                <a
                  href={
                    endpoint
                      ? `/developers?protocol=${endpoint.id}#request-builder`
                      : '/developers#request-builder'
                  }
                >
                  {t('Request builder')} <ArrowUpRight aria-hidden='true' />
                </a>
              </div>
            )}
          </section>

          <ol
            className='lmm-core-steps'
            aria-label={t('Explore {{brand}}', { brand: brandName })}
          >
            {[
              { label: 'Home', chapter: 0 },
              { label: 'Store', chapter: 1 },
              { label: 'Ecosystem', chapter: 2 },
              { label: 'Future', chapter: 3 },
            ].map(({ label, chapter }) => (
              <li
                key={label}
                data-cinema-step
                data-active={chapter === 0 || undefined}
              >
                <button
                  type='button'
                  data-cinema-jump={chapter}
                  aria-pressed={chapter === 0}
                >
                  <span className='lmm-chapter-number' aria-hidden='true'>
                    {String(chapter + 1).padStart(2, '0')}
                  </span>
                  <span>{t(label)}</span>
                </button>
              </li>
            ))}
          </ol>
          <section className='lmm-scene-panel' data-cinema-panel='1'>
            <canvas
              className='lmm-chapter-film'
              data-chapter-film='1'
              aria-hidden='true'
            />
            <p className='lmm-home-eyebrow'>
              <span className='lmm-chapter-number'>02</span>
              {t('Store')}
            </p>
            <h2>{t('A store for our community.')}</h2>
            <div className='lmm-world-actions'>{storeAction}</div>
          </section>
          <section className='lmm-scene-panel' data-cinema-panel='2'>
            <canvas
              className='lmm-chapter-film'
              data-chapter-film='2'
              aria-hidden='true'
            />
            <p className='lmm-home-eyebrow'>
              <span className='lmm-chapter-number'>03</span>
              {t('Ecosystem')}
            </p>
            <h2>{t('One ecosystem. Many ways in.')}</h2>
            <div className='lmm-world-links'>
              {navigation.developers && (
                <a className='lmm-core-link' href='/developers'>
                  {t('Explore plugins')} <Arrow />
                </a>
              )}
              {navigation.directory && (
                <a className='lmm-core-link' href='/ai-directory'>
                  {t('AI directory')} <Arrow />
                </a>
              )}
            </div>
          </section>
          <section className='lmm-scene-panel' data-cinema-panel='3'>
            <canvas
              className='lmm-chapter-film'
              data-chapter-film='3'
              aria-hidden='true'
            />
            <p className='lmm-home-eyebrow'>
              <span className='lmm-chapter-number'>04</span>
              {t('Future')}
            </p>
            <h2>{t('The next world is ours to build.')}</h2>
            <RepositoryLink
              kind='project'
              className='lmm-core-link lmm-world-primary'
            />
          </section>
        </div>
      </section>
    </main>
  )
}
