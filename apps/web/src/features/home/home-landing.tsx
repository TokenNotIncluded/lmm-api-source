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
import { Play, Pause, PencilLine, Paintbrush } from 'lucide-react'
import type { Ref } from 'react'

import { DEFAULT_SYSTEM_NAME } from '@/lib/constants'

import './homepage-canvas.css'

type HomeLandingProps = {
  rootRef: Ref<HTMLElement>
  brandName: string
  t: (key: string) => string
}

export function HomeLanding({ rootRef, brandName, t }: HomeLandingProps) {
  return (
    <main
      className='lmm-home lmm-home-canvas'
      ref={rootRef}
      data-motion='loading'
      aria-labelledby='lmm-home-title'
    >
      <div className='lmm-cinema' data-cinema>
        <h1
          id='lmm-home-title'
          data-custom={brandName !== DEFAULT_SYSTEM_NAME ? '' : undefined}
        >
          {brandName}
        </h1>
        <div className='lmm-tide-fallback' aria-hidden='true' />
        <canvas data-tide aria-hidden='true' />
        <button
          type='button'
          className='lmm-art-toggle'
          data-illustration-toggle
          hidden
        >
          <span data-ink>
            <PencilLine aria-hidden='true' />
            {t('Line art')}
          </span>
          <span data-color hidden>
            <Paintbrush aria-hidden='true' />
            {t('Color in')}
          </span>
        </button>
        <button
          className='lmm-motion-toggle'
          type='button'
          data-motion-toggle
          hidden
          aria-pressed='false'
          aria-label={t('Pause')}
          aria-labelledby='lmm-home-motion-pause-label'
        >
          <Pause data-pause-icon aria-hidden='true' />
          <span data-play-icon hidden>
            <Play aria-hidden='true' />
          </span>
          <span
            id='lmm-home-motion-pause-label'
            className='sr-only'
            data-pause-label
          >
            {t('Pause')}
          </span>
          <span
            id='lmm-home-motion-play-label'
            className='sr-only'
            data-play-label
            hidden
          >
            {t('Resume')}
          </span>
        </button>
      </div>
    </main>
  )
}
