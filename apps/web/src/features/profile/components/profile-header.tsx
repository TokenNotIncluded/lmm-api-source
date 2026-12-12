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
import { Share01Icon } from '@hugeicons/core-free-icons'
import { HugeiconsIcon } from '@hugeicons/react'
import { Link } from '@tanstack/react-router'
import {
  ArrowUpRight,
  ChevronDown,
  KeyRound,
  Link2,
  MonitorSmartphone,
} from 'lucide-react'
import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { UserAvatar } from '@/components/user-avatar'
import { walletProjection } from '@/features/wallet/lib/wallet-projection'
import { formatCompactNumber, formatNumber } from '@/lib/format'
import { getRoleLabel } from '@/lib/roles'
import { useAuthStore } from '@/stores/auth-store'

import { useProfileActivity } from '../hooks/use-profile-activity'
import { getDisplayName } from '../lib'
import {
  buildProfileDailyUsage,
  buildProfileUsageSummary,
  type ProfileDailyUsage,
} from '../lib/activity'
import type { UserProfile } from '../types'
import { ProfileActivity } from './profile-activity'
import { ProfileShareDialog } from './profile-share-dialog'

interface ProfileHeaderProps {
  profile: UserProfile | null
  loading: boolean
  passkeyAvailable?: boolean
}
interface ProfileStat {
  label: string
  value: string
  loading?: boolean
}

function ProfileStatRail({ stats }: { stats: ProfileStat[] }) {
  return (
    <dl
      data-testid='profile-activity-stats'
      className='grid grid-cols-2 gap-x-5 gap-y-5 sm:grid-cols-3 xl:grid-cols-5'
    >
      {stats.map((stat) => (
        <div
          key={stat.label}
          className='min-w-0 space-y-1 first:col-span-2 sm:first:col-span-1'
        >
          <dt className='text-muted-foreground text-xs leading-5'>
            {stat.label}
          </dt>
          <dd className='text-foreground text-xl font-medium break-words tabular-nums sm:text-2xl'>
            {stat.loading ? (
              <Skeleton className='h-7 w-20 rounded-md' />
            ) : (
              stat.value
            )}
          </dd>
        </div>
      ))}
    </dl>
  )
}

function ProfileOverviewSkeleton({ days }: { days: ProfileDailyUsage[] }) {
  const { t } = useTranslation()
  const stats = [
    'Tokens in the past year',
    'Peak daily tokens',
    'API Requests',
    'Current streak',
    'Longest streak this year',
  ].map((label) => ({ label: t(label), value: '', loading: true }))
  return (
    <section
      data-testid='profile-overview-skeleton'
      className='space-y-7 py-3 sm:space-y-9 sm:py-5'
    >
      <div className='flex items-center gap-5'>
        <Skeleton className='size-14 shrink-0 rounded-full sm:size-16' />
        <div className='space-y-3'>
          <Skeleton className='h-8 w-48 max-w-full' />
          <Skeleton className='h-5 w-32' />
        </div>
      </div>
      <Skeleton className='h-32 w-full rounded-2xl' />
      <ProfileActivity
        days={days}
        activeDays={0}
        loading
        error={null}
        onRetry={() => undefined}
      >
        <ProfileStatRail stats={stats} />
      </ProfileActivity>
    </section>
  )
}

export function ProfileHeader({
  profile,
  loading,
  passkeyAvailable = false,
}: ProfileHeaderProps) {
  const { t, i18n } = useTranslation()
  const canManageKeys = useAuthStore(
    (state) => state.auth.user?.permissions?.api_key_management === true
  )
  const [shareOpen, setShareOpen] = useState(false)
  const activityQuery = useProfileActivity(
    profile?.created_time,
    Boolean(profile) && !loading
  )
  const days = useMemo(
    () => buildProfileDailyUsage(activityQuery.data ?? [], activityQuery.range),
    [activityQuery.data, activityQuery.range]
  )
  const summary = useMemo(() => buildProfileUsageSummary(days), [days])
  if (loading) return <ProfileOverviewSkeleton days={days} />
  if (!profile) return null

  const locale = i18n.resolvedLanguage || i18n.language
  const displayName = getDisplayName(profile)
  const wallet = walletProjection(profile)
  const activityLoading = activityQuery.isPending && !activityQuery.data
  const activityError = activityQuery.data ? null : activityQuery.error
  const streakSuffix = summary.currentStreakCapped ? '+' : ''
  const requests =
    profile.usage_projection_available === true &&
    Number.isSafeInteger(profile.request_count) &&
    profile.request_count >= 0
      ? profile.request_count
      : null
  const stats: ProfileStat[] = [
    {
      label: t('Tokens in the past year'),
      value:
        summary.totalTokens === null
          ? t('Unavailable')
          : formatCompactNumber(summary.totalTokens, locale),
      loading: activityLoading,
    },
    {
      label: t('Peak daily tokens'),
      value:
        summary.peakDailyTokens === null
          ? t('Unavailable')
          : formatCompactNumber(summary.peakDailyTokens, locale),
      loading: activityLoading,
    },
    {
      label: t('API Requests'),
      value:
        requests === null
          ? t('Unavailable')
          : formatCompactNumber(requests, locale),
    },
    {
      label: t('Current streak'),
      value: `${formatNumber(summary.currentStreak, locale)}${streakSuffix} ${t('days')}`,
      loading: activityLoading,
    },
    {
      label: t('Longest streak this year'),
      value: `${formatNumber(summary.longestStreak, locale)} ${t('days')}`,
      loading: activityLoading,
    },
  ]
  if (activityError) for (const index of [0, 1, 3, 4]) stats[index].value = '—'

  return (
    <section
      data-testid='profile-overview'
      className='space-y-7 py-3 sm:space-y-9 sm:py-5'
      aria-labelledby='profile-display-name'
    >
      <div className='flex flex-wrap items-center justify-between gap-x-6 gap-y-2'>
        <div className='flex min-w-0 items-center gap-4'>
          <UserAvatar
            name={profile.username || displayName}
            email={profile.email}
            alt={displayName}
            className='size-14 shrink-0 rounded-full sm:size-16'
            fallbackClassName='text-2xl'
            gravatarSize={160}
          />
          <div className='min-w-0 space-y-1'>
            <h1
              id='profile-display-name'
              className='text-foreground !font-sans text-2xl font-semibold tracking-tight [overflow-wrap:anywhere] sm:text-3xl'
            >
              {displayName}
            </h1>
            <div className='text-muted-foreground flex flex-wrap items-center gap-x-3 gap-y-1 text-sm'>
              <span className='break-all'>@{profile.username}</span>
              <span>{getRoleLabel(profile.role)}</span>
              <span className='font-mono text-xs'>
                {t('User ID')}: {profile.id}
              </span>
            </div>
          </div>
        </div>
        <div className='flex flex-wrap items-center gap-x-3'>
          <span className='text-muted-foreground flex items-center gap-2 text-xs'>
            <span
              className={
                profile.status === 1
                  ? 'bg-success size-1.5 rounded-full'
                  : 'bg-destructive size-1.5 rounded-full'
              }
              aria-hidden='true'
            />
            {profile.status === 1 ? t('Enabled') : t('Disabled')}
          </span>
          <Button
            variant='ghost'
            className='min-h-11'
            onClick={() => setShareOpen(true)}
          >
            <HugeiconsIcon icon={Share01Icon} strokeWidth={2} />
            {t('Share profile')}
          </Button>
        </div>
      </div>

      <nav
        aria-label={t('Security')}
        className='[&_a]:hover:bg-muted [&_a]:focus-visible:outline-ring [&_svg]:text-muted-foreground flex flex-wrap items-center gap-x-4 gap-y-1 text-sm font-medium [&_a]:flex [&_a]:min-h-11 [&_a]:items-center [&_a]:gap-2 [&_a]:rounded-lg [&_a]:px-2 [&_a]:py-1.5 [&_a]:wrap-anywhere [&_a]:focus-visible:outline-2 [&_svg]:size-4 [&_svg]:shrink-0'
      >
        <Link
          to='/profile'
          search={{ tab: 'account' }}
          hash='profile-bindings-title'
        >
          <Link2 aria-hidden='true' />
          {t('Account Bindings')}
        </Link>
        {passkeyAvailable && (
          <Link to='/profile' search={{ tab: 'security' }} hash='passkey'>
            <KeyRound aria-hidden='true' />
            {t('Passkey Login')}
          </Link>
        )}
        <Link to='/profile' search={{ tab: 'security' }} hash='login-sessions'>
          <MonitorSmartphone aria-hidden='true' />
          {t('Login sessions')}
        </Link>
      </nav>

      <div className='bg-card flex flex-wrap items-center justify-between gap-x-8 gap-y-3 rounded-2xl px-5 py-4 sm:px-6 sm:py-5'>
        <div className='min-w-0 flex-1 basis-72 space-y-1.5'>
          <h2 className='text-sm font-medium'>{t('Personal wallet')}</h2>
          <p
            data-testid='profile-wallet-balance'
            className='text-2xl font-medium tracking-tight [overflow-wrap:anywhere] tabular-nums sm:text-3xl'
          >
            {wallet.available === null ? (
              t('Unavailable')
            ) : (
              <>
                {formatNumber(wallet.available, locale)}{' '}
                <span className='text-muted-foreground text-base font-normal'>
                  {t('Credits')}
                </span>
              </>
            )}
          </p>
          <p className='text-muted-foreground max-w-prose text-xs leading-relaxed'>
            {t(
              'Personal and team balances are managed separately. Set spending limits for each account.'
            )}
          </p>
        </div>
        <div className='flex min-w-0 flex-wrap items-start gap-x-4 gap-y-1'>
          <Button
            variant='outline'
            className='h-auto min-h-11 max-w-full whitespace-normal'
            render={<Link to='/wallet' />}
          >
            {t('Open wallet')}
            <ArrowUpRight className='size-4' aria-hidden='true' />
          </Button>
          <details className='group min-w-0'>
            <summary className='text-muted-foreground hover:text-foreground focus-visible:outline-ring flex min-h-11 w-fit cursor-pointer list-none items-center gap-2 rounded-sm text-sm font-medium focus-visible:outline-2 focus-visible:outline-offset-2'>
              {t('Account shortcuts')}
              <ChevronDown
                className='size-4 shrink-0 group-open:rotate-180 motion-safe:transition-transform'
                aria-hidden='true'
              />
            </summary>
            <nav
              aria-label={t('Account shortcuts')}
              className='[&_a]:focus-visible:outline-ring grid text-sm [&_a]:flex [&_a]:min-h-11 [&_a]:items-center [&_a]:rounded-sm [&_a]:underline-offset-4 [&_a]:hover:underline [&_a]:focus-visible:outline-2'
            >
              <Link to='/profile' search={{ tab: 'account' }}>
                {t('Account & budget')}
              </Link>
              <Link to='/profile' search={{ tab: 'teams' }}>
                {t('Teams')}
              </Link>
              {canManageKeys && <Link to='/keys'>{t('API Keys')}</Link>}
              <Link to='/profile/share'>{t('Create GitHub badge')}</Link>
            </nav>
          </details>
        </div>
      </div>

      <ProfileActivity
        days={days}
        activeDays={summary.activeDays}
        loading={activityLoading}
        error={activityError}
        onRetry={() => void activityQuery.refetch()}
      >
        <ProfileStatRail stats={stats} />
        {!activityLoading && !activityError && (
          <p className='text-muted-foreground text-xs leading-relaxed'>
            {t('Images')}: {formatNumber(summary.totalImages, locale)}
            {' · '}
            {t('Platform sponsored requests')}:{' '}
            {formatNumber(summary.sponsoredRequests, locale)}
          </p>
        )}
      </ProfileActivity>
      <ProfileShareDialog
        open={shareOpen}
        onOpenChange={setShareOpen}
        profile={profile}
        days={days}
        summary={summary}
        activityAvailable={Boolean(activityQuery.data)}
      />
    </section>
  )
}
