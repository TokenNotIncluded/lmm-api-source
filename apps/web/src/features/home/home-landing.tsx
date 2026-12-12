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

import { LmmBrandMark } from '@/components/lmm-brand-mark'

import './homepage-canvas.css'

const homeOrbitUrl = new URL('./assets/motion-orbit.svg', import.meta.url).href

type HomeLandingProps = {
  rootRef: Ref<HTMLElement>
  brandName: string
  showBrandMark: boolean
  t: (key: string) => string
  primaryAction: ReactNode
}

export function HomeLanding({
  rootRef,
  brandName,
  showBrandMark,
  t,
  primaryAction,
}: HomeLandingProps) {
  return (
    <main
      className='lmm-home lmm-home-canvas'
      ref={rootRef}
      data-motion='loading'
      aria-labelledby='lmm-home-title'
    >
      <h1 className='sr-only' id='lmm-home-title'>
        {brandName}
      </h1>
      <div className='lmm-cinema' data-cinema>
        <div className='lmm-poster-art' aria-hidden='true'>
          <img
            className='lmm-poster-fallback'
            src={homeOrbitUrl}
            alt=''
            decoding='async'
          />
          <canvas data-film />
          {showBrandMark && <LmmBrandMark className='lmm-orbit-mark' />}
        </div>
        {primaryAction}
        <button
          className='lmm-motion-toggle'
          type='button'
          data-motion-toggle
          hidden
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
          <span className='sr-only' data-pause-label>
            {t('Pause')}
          </span>
          <span className='sr-only' data-play-label hidden>
            {t('Resume')}
          </span>
        </button>
      </div>
    </main>
  )
}
