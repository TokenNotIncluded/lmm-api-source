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
import type { ReactNode } from 'react'

import { HtmlContent } from '@/components/html-content'
import { RepositoryLink } from '@/features/repositories/repository-link'
import type { HeaderNavModules } from '@/lib/header-nav-config'

type TFunction = {
  (key: string): string
  (key: string, options: Record<string, unknown>): string
}

type HomeLandingProps = {
  brandName: string
  footerHtml?: string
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
  brandName,
  footerHtml,
  navigation,
  t,
  toolMarketAction,
  primaryAction,
  storeAction,
  pricingAction,
}: HomeLandingProps) {
  return (
    <main className='lmm-home'>
      <section className='lmm-home-hero' aria-labelledby='lmm-home-title'>
        <p className='lmm-home-brand'>{brandName}</p>
        <h1 id='lmm-home-title'>{t('ssmcpd')}</h1>
        <p className='lmm-intro-description'>{t('Mount your MCP resources')}</p>
        <div className='lmm-intro-actions'>
          {toolMarketAction}
          {primaryAction}
        </div>
        <nav
          className='lmm-home-links'
          aria-label={t('Explore {{brand}}', { brand: brandName })}
        >
          {storeAction}
          {pricingAction}
          {navigation.developers && (
            <a className='lmm-text-link' href='/developers'>
              {t('Explore plugins')} <Arrow />
            </a>
          )}
          {navigation.directory && (
            <a className='lmm-text-link' href='/ai-directory'>
              {t('AI directory')} <Arrow />
            </a>
          )}
        </nav>
      </section>
      <footer className='lmm-home-footer'>
        <div>
          <RepositoryLink kind='project' className='lmm-home-repository' />
        </div>
        {footerHtml && (
          <HtmlContent
            content={footerHtml}
            variant='inline'
            className='custom-footer'
          />
        )}
      </footer>
    </main>
  )
}
