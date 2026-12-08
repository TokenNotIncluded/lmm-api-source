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
import type { ReactNode, Ref } from 'react'

import { RepositoryLink } from '@/features/repositories/repository-link'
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
  toolMarketAction: ReactNode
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

/** Presentation only. Account state and actions stay in ForgeHome. */
export function HomeLanding({
  rootRef,
  brandName,
  navigation,
  t,
  toolMarketAction,
  primaryAction,
  storeAction,
  pricingAction,
}: HomeLandingProps) {
  const headline = t('Connect once. Start building.')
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
            <canvas data-film />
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
              <span className='lmm-home-signal' aria-hidden='true' />
              <span>{brandName}</span>
              <span className='lmm-home-eyebrow-divider' aria-hidden='true'>
                /
              </span>
              <span>{t('AI community hub')}</span>
            </p>
            <h1 id='lmm-home-title'>{headline}</h1>
            <p className='lmm-intro-description'>
              {t(
                'Discover MCP tools, AI models, clients, and community creations in one connected hub.'
              )}
            </p>
            <div className='lmm-intro-actions'>
              {toolMarketAction}
              {primaryAction}
              {pricingAction}
            </div>
            <ul
              className='lmm-home-topics'
              aria-label={t('Explore {{brand}}', { brand: brandName })}
            >
              <li>{t('Models and pricing')}</li>
              <li>{t('Tool market')}</li>
              <li>{t('Store')}</li>
            </ul>
          </section>

          <ol
            className='lmm-core-steps'
            aria-label={t('Explore {{brand}}', { brand: brandName })}
          >
            {[
              { label: 'Home', chapter: 0 },
              { label: 'Store', chapter: 1 },
              { label: 'Tool market', chapter: 2 },
              { label: 'Ecosystem', chapter: 3 },
              { label: 'Future', chapter: 4 },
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
            <p>
              {t(
                'Discover digital goods from community sellers. Browse, order, and collect in one place.'
              )}
            </p>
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
              {t('Tool market')}
            </p>
            <h2>{t('Put more tools in your AI’s hands.')}</h2>
            <p>
              {t(
                'Explore MCP tool services in the tool market. Connect the capabilities your next idea needs.'
              )}
            </p>
            <a className='lmm-core-link lmm-world-primary' href='/ssmcp'>
              {t('Open ssmcpd')} <Arrow />
            </a>
          </section>
          <section className='lmm-scene-panel' data-cinema-panel='3'>
            <canvas
              className='lmm-chapter-film'
              data-chapter-film='3'
              aria-hidden='true'
            />
            <p className='lmm-home-eyebrow'>
              <span className='lmm-chapter-number'>04</span>
              {t('Ecosystem')}
            </p>
            <h2>{t('One ecosystem. Many ways in.')}</h2>
            <p>
              {t(
                'Pi and dsh plugins, useful websites, and new connections. Find your place in the LMM ecosystem.'
              )}
            </p>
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
          <section className='lmm-scene-panel' data-cinema-panel='4'>
            <canvas
              className='lmm-chapter-film'
              data-chapter-film='4'
              aria-hidden='true'
            />
            <p className='lmm-home-eyebrow'>
              <span className='lmm-chapter-number'>05</span>
              {t('Future')}
            </p>
            <h2>{t('The next world is ours to build.')}</h2>
            <p>
              {t(
                'An idea becomes a tool. A tool opens a new path. Bring your imagination, and help shape what comes next.'
              )}
            </p>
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
