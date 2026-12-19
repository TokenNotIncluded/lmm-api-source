/* Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later */
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Check, Plus, Users } from 'lucide-react'
import { useRef, useState, type FormEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'

import { Alert, AlertDescription } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { toIntlLocale } from '@/i18n/languages'
import { useAuthStore } from '@/stores/auth-store'

import * as teams from './api'
import { TeamBudgetPanel } from './budget-panel'

const selectClass =
  'border-input bg-background min-h-11 rounded-md border px-3 py-2 text-sm'
type Pending = { label: string; detail: string; run: () => Promise<unknown> }

export function TeamsPanel() {
  const auth = useAuthStore((state) => state.auth)
  if (!auth.user || !auth.session?.sid) return null
  const scope = { userId: auth.user.id, sessionId: auth.session.sid }
  return <Workspace key={`${scope.userId}:${scope.sessionId}`} scope={scope} />
}

function Workspace({ scope }: { scope: teams.TeamScope }) {
  const { t } = useTranslation()
  const client = useQueryClient()
  const prefix = ['native-teams', scope.userId, scope.sessionId] as const
  const [teamId, setTeamId] = useState<number>()
  const [createOpen, setCreateOpen] = useState(false)
  const [creationUsed, setCreationUsed] = useState(false)
  const [newName, setNewName] = useState('')
  const [after, setAfter] = useState(0)
  const [inboxAfter, setInboxAfter] = useState(0)
  const [busy, setBusy] = useState(false)
  const [notice, setNotice] = useState('')
  const [pending, setPending] = useState<Pending>()
  const write = useRef(false)
  const list = useQuery({
    queryKey: [...prefix, 'teams', after],
    queryFn: ({ signal }) => teams.listTeams(scope, after, signal),
    retry: false,
  })
  const inbox = useQuery({
    queryKey: [...prefix, 'invitations', inboxAfter],
    queryFn: ({ signal }) =>
      teams.listInvitations(scope, undefined, inboxAfter, signal),
    retry: false,
  })
  const creation = useQuery({
    queryKey: [...prefix, 'creation-status'],
    queryFn: ({ signal }) => teams.teamCreationStatus(scope, signal),
    retry: false,
  })
  // A server-confirmed used slot is definitive even if this page does not list
  // the original team (e.g. transfer, closure or another page).
  const creationBlocked =
    creationUsed ||
    creation.data?.can_create === false ||
    list.data?.some((team) => team.created_by_user_id === scope.userId) === true
  const quotaNotice = t(
    'You have already created a team. You can still join other teams by invitation.'
  )
  const selected =
    list.data?.find((team) => team.id === teamId) ?? list.data?.[0]

  async function run(action: () => Promise<unknown>, creating = false) {
    if (write.current || !teams.currentTeamScope(scope)) return
    write.current = true
    setBusy(true)
    setNotice('')
    try {
      await action()
      if (!teams.currentTeamScope(scope)) return
      setPending(undefined)
      toast.success(t('Update succeeded'))
      await client.invalidateQueries({ queryKey: prefix })
    } catch (error) {
      if (!teams.currentTeamScope(scope)) return
      const kind = error instanceof teams.TeamFailure ? error.kind : 'unknown'
      setPending(undefined)
      if (creating && kind === 'creation_limit') setCreationUsed(true)
      setNotice(
        kind === 'creation_limit'
          ? quotaNotice
          : kind === 'unknown'
            ? t(
                'Save result is unknown. Check the original operation before continuing.'
              )
            : kind === 'conflict'
              ? creating
                ? t(
                    'The server declined to create this team. Check My teams before trying again.'
                  )
                : t(
                    'This change could not be applied. Review the latest team details before trying again.'
                  )
              : t('Request failed')
      )
      await client.invalidateQueries({ queryKey: prefix })
    } finally {
      write.current = false
      setBusy(false)
    }
  }
  return (
    <section className='space-y-8' aria-label={t('Teams')}>
      <header className='flex flex-wrap items-start justify-between gap-4'>
        <div className='max-w-xl space-y-2'>
          <h2 className='text-lg font-semibold'>{t('My teams')}</h2>
          <p className='text-muted-foreground text-sm leading-relaxed'>
            {t('Manage team access, API keys, and spending in one place.')}
          </p>
        </div>
        <Button
          disabled={busy || creationBlocked}
          onClick={() => {
            setNotice('')
            setCreateOpen(true)
          }}
        >
          <Plus className='size-4' />
          {t('Create team')}
        </Button>
      </header>
      {creationBlocked && !createOpen && <p role='status'>{quotaNotice}</p>}
      {notice &&
        !createOpen &&
        !(creationBlocked && notice === quotaNotice) && (
          <Alert role='alert'>
            <AlertDescription>{notice}</AlertDescription>
          </Alert>
        )}
      {list.isPending ? (
        <p role='status'>{t('Loading')}</p>
      ) : list.isError ? (
        <Alert role='alert'>
          <AlertDescription className='flex flex-wrap items-center justify-between gap-3'>
            <span>{t('Request failed')}</span>
            <Button
              variant='outline'
              size='sm'
              onClick={() => void list.refetch()}
            >
              {t('Retry')}
            </Button>
          </AlertDescription>
        </Alert>
      ) : (
        <>
          {!list.data?.length ? (
            <div className='bg-muted/40 flex items-start gap-4 rounded-xl p-6'>
              <Users className='text-muted-foreground mt-1 size-6 shrink-0' />
              <div className='space-y-2'>
                <p className='font-medium'>{t('No teams yet')}</p>
                {!creationBlocked && (
                  <p className='text-muted-foreground text-sm'>
                    {t('Create a team to share access.')}
                  </p>
                )}
              </div>
            </div>
          ) : (
            <div
              className='grid gap-3 sm:grid-cols-2 xl:grid-cols-3'
              aria-label={t('Select team')}
            >
              {list.data?.map((team) => (
                <button
                  type='button'
                  key={team.id}
                  aria-pressed={selected?.id === team.id}
                  onClick={() => setTeamId(team.id)}
                  className={`focus-visible:ring-ring flex min-w-0 items-center gap-3 rounded-xl p-4 text-left transition-colors focus-visible:ring-2 focus-visible:outline-none ${
                    selected?.id === team.id
                      ? 'bg-primary/8 ring-primary/25 ring-1'
                      : 'bg-muted/40 hover:bg-muted/70'
                  }`}
                >
                  <span className='bg-background flex size-10 shrink-0 items-center justify-center rounded-lg'>
                    <Users className='size-5' />
                  </span>
                  <span className='min-w-0 flex-1'>
                    <span className='block truncate text-sm font-medium'>
                      {team.name}
                    </span>
                    <span className='text-muted-foreground mt-1 block text-xs'>
                      {t(
                        team.role === 'owner'
                          ? 'Owner'
                          : team.role === 'admin'
                            ? 'Administrator'
                            : 'Member'
                      )}
                    </span>
                  </span>
                  {selected?.id === team.id && (
                    <Check className='text-primary size-4 shrink-0' />
                  )}
                </button>
              ))}
            </div>
          )}
          <Pager
            after={after}
            last={list.data?.at(-1)?.id}
            full={list.data?.length === 100}
            change={setAfter}
          />
          {selected && (
            <TeamDetail
              key={`${selected.id}:${selected.version}:${selected.membership_version}`}
              scope={scope}
              team={selected}
              busy={busy}
              run={run}
              confirm={setPending}
              prefix={prefix}
            />
          )}
        </>
      )}
      <section className='space-y-3 border-t pt-6'>
        <h3 className='font-medium'>{t('Invitations')}</h3>
        {inbox.isPending ? (
          <p role='status'>{t('Loading')}</p>
        ) : inbox.isError ? (
          <p role='alert'>{t('Request failed')}</p>
        ) : (
          <>
            <InviteRows
              items={inbox.data ?? []}
              busy={busy}
              onAction={(invite, action) =>
                void run(() => teams.respondToInvite(scope, invite, action))
              }
            />
            <Pager
              after={inboxAfter}
              last={inbox.data?.at(-1)?.id}
              full={inbox.data?.length === 100}
              change={setInboxAfter}
            />
          </>
        )}
      </section>
      <Dialog
        open={createOpen}
        onOpenChange={(open) => {
          if (!busy) {
            setCreateOpen(open)
            if (!open) setNewName('')
          }
        }}
      >
        <DialogContent className='sm:max-w-md'>
          <DialogHeader>
            <DialogTitle>{t('Create team')}</DialogTitle>
            <DialogDescription>
              {t(
                'Each account can create one team in total. Transferring or closing it does not reset the limit.'
              )}
            </DialogDescription>
          </DialogHeader>
          <form
            className='space-y-5'
            onSubmit={(event) => {
              event.preventDefault()
              if (!newName.trim() || busy || creationBlocked) return
              void run(async () => {
                const created = await teams.createTeam(scope, newName.trim())
                setCreationUsed(true)
                setTeamId(created.id)
                setAfter(0)
                setCreateOpen(false)
                setNewName('')
              }, true)
            }}
          >
            <div className='space-y-2'>
              <Label htmlFor='new-team-name'>{t('Team name')}</Label>
              <Input
                id='new-team-name'
                maxLength={100}
                required
                autoComplete='off'
                value={newName}
                disabled={busy}
                onChange={(event) => setNewName(event.target.value)}
              />
            </div>
            {(notice || creationBlocked) && (
              <Alert role='alert'>
                <AlertDescription>{notice || quotaNotice}</AlertDescription>
              </Alert>
            )}
            <DialogFooter>
              <Button
                type='button'
                variant='outline'
                disabled={busy}
                onClick={() => setCreateOpen(false)}
              >
                {t('Cancel')}
              </Button>
              <Button
                type='submit'
                disabled={busy || creationBlocked || !newName.trim()}
              >
                {t(busy ? 'Creating...' : 'Create team')}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>
      <Dialog
        open={Boolean(pending)}
        onOpenChange={(open) => {
          if (!open && !busy) setPending(undefined)
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{pending?.label}</DialogTitle>
            <DialogDescription>{pending?.detail}</DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button
              variant='outline'
              disabled={busy}
              onClick={() => setPending(undefined)}
            >
              {t('Cancel')}
            </Button>
            <Button
              disabled={busy || !pending}
              onClick={() => pending && void run(pending.run)}
            >
              {t('Confirm')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </section>
  )
}

function Pager({
  after,
  last,
  full,
  change,
}: {
  after: number
  last?: number
  full: boolean
  change: (value: number) => void
}) {
  const { t } = useTranslation()
  if (!after && !full) return null
  return (
    <div className='flex gap-2'>
      <Button
        size='sm'
        variant='outline'
        disabled={!after}
        onClick={() => change(0)}
      >
        {t('First page')}
      </Button>
      <Button
        size='sm'
        variant='outline'
        disabled={!full || !last}
        onClick={() => last && change(last)}
      >
        {t('Next page')}
      </Button>
    </div>
  )
}

function InviteRows({
  items,
  busy,
  outgoing,
  onAction,
}: {
  items: teams.Invitation[]
  busy: boolean
  outgoing?: 'owner' | 'admin'
  onAction: (
    invite: teams.Invitation,
    action: 'accept' | 'reject' | 'withdraw'
  ) => void
}) {
  const { t, i18n } = useTranslation()
  const statuses = {
    pending: t('Pending'),
    accepted: t('Accepted'),
    rejected: t('Rejected'),
    withdrawn: t('Withdrawn'),
    expired: t('Expired'),
    stale: t('Unavailable'),
  }
  if (!items.length) {
    return <p className='text-muted-foreground text-sm'>{t('No data')}</p>
  }
  return (
    <div className='divide-y'>
      {items.map((invite) => (
        <div
          key={invite.id}
          className='flex flex-wrap items-center justify-between gap-3 py-3 text-sm'
        >
          <div className='space-y-1'>
            <p>
              {t('Team')} {invite.team_id} · {t('User ID')}{' '}
              {invite.recipient_user_id}
            </p>
            <p className='text-muted-foreground'>
              {t(invite.role === 'admin' ? 'Administrator' : 'Member')} ·{' '}
              {statuses[invite.status]} ·{' '}
              {new Intl.DateTimeFormat(
                toIntlLocale(i18n.resolvedLanguage ?? i18n.language),
                { dateStyle: 'medium', timeStyle: 'short' }
              ).format(invite.expires_at * 1000)}
            </p>
          </div>
          {invite.status === 'pending' &&
            (!outgoing || outgoing === 'owner' || invite.role === 'member') && (
              <div className='flex gap-2'>
                {outgoing ? (
                  <Button
                    size='sm'
                    variant='outline'
                    disabled={busy}
                    onClick={() => onAction(invite, 'withdraw')}
                  >
                    {t('Withdraw')}
                  </Button>
                ) : (
                  <>
                    <Button
                      size='sm'
                      disabled={busy}
                      onClick={() => onAction(invite, 'accept')}
                    >
                      {t('Accept')}
                    </Button>
                    <Button
                      size='sm'
                      variant='outline'
                      disabled={busy}
                      onClick={() => onAction(invite, 'reject')}
                    >
                      {t('Reject')}
                    </Button>
                  </>
                )}
              </div>
            )}
        </div>
      ))}
    </div>
  )
}

function TeamDetail({
  scope,
  team,
  busy,
  run,
  confirm,
  prefix,
}: {
  scope: teams.TeamScope
  team: teams.Team
  busy: boolean
  run: (action: () => Promise<unknown>) => Promise<void>
  confirm: (value: Pending) => void
  prefix: readonly ['native-teams', number, string]
}) {
  const { t, i18n } = useTranslation()
  const [name, setName] = useState(team.name)
  const [recipient, setRecipient] = useState('')
  const [role, setRole] = useState<'admin' | 'member'>('member')
  const [canSpend, setCanSpend] = useState(false)
  const [memberAfter, setMemberAfter] = useState(0)
  const [inviteAfter, setInviteAfter] = useState(0)
  const [keyAfter, setKeyAfter] = useState(0)
  const [secret, setSecret] = useState('')
  const manager = team.role !== 'member'
  const members = useQuery({
    queryKey: [...prefix, team.id, 'members', memberAfter],
    queryFn: ({ signal }) =>
      teams.listMembers(scope, team.id, memberAfter, signal),
    retry: false,
  })
  const invitations = useQuery({
    queryKey: [...prefix, team.id, 'invites', inviteAfter],
    queryFn: ({ signal }) =>
      teams.listInvitations(scope, team.id, inviteAfter, signal),
    enabled: manager,
    retry: false,
  })
  const keys = useQuery({
    queryKey: [...prefix, team.id, 'keys', keyAfter],
    queryFn: ({ signal }) => teams.listKeys(scope, team.id, keyAfter, signal),
    retry: false,
  })
  const recipientId = Number(recipient)
  function invite(event: FormEvent) {
    event.preventDefault()
    if (!Number.isSafeInteger(recipientId) || recipientId <= 0) return
    void run(async () => {
      await teams.inviteMember(scope, team.id, recipientId, role, canSpend)
      setRecipient('')
    })
  }
  return (
    <div className='min-w-0 space-y-5'>
      <div className='flex flex-wrap items-center gap-3'>
        <Badge variant='secondary'>
          {t(
            team.role === 'owner'
              ? 'Owner'
              : team.role === 'admin'
                ? 'Administrator'
                : 'Member'
          )}
        </Badge>
        {team.can_spend && (
          <Badge variant='outline'>{t('Allow spending')}</Badge>
        )}
      </div>
      <Tabs defaultValue='members' className='min-w-0'>
        <TabsList variant='navigation' aria-label={t('Team settings')}>
          <TabsTrigger value='members'>{t('Members')}</TabsTrigger>
          <TabsTrigger value='budget'>{t('Spending limits')}</TabsTrigger>
          <TabsTrigger value='keys'>{t('API keys')}</TabsTrigger>
          {manager && (
            <TabsTrigger value='settings'>{t('Settings')}</TabsTrigger>
          )}
        </TabsList>
        <TabsContent value='members' className='space-y-7'>
          <section className='space-y-3'>
            <h3 className='font-medium'>{t('Members')}</h3>
            {members.isPending ? (
              <p role='status'>{t('Loading')}</p>
            ) : members.isError ? (
              <p role='alert'>{t('Request failed')}</p>
            ) : (
              <>
                <div className='divide-y'>
                  {members.data?.map((member) => (
                    <MemberRow
                      key={`${member.user_id}:${member.membership_version}`}
                      member={member}
                      scope={scope}
                      team={team}
                      busy={busy}
                      run={run}
                      confirm={confirm}
                    />
                  ))}
                </div>
                <Pager
                  after={memberAfter}
                  last={members.data?.at(-1)?.user_id}
                  full={members.data?.length === 100}
                  change={setMemberAfter}
                />
              </>
            )}
          </section>
          {manager && (
            <section className='space-y-4 border-t pt-6'>
              <h3 className='font-medium'>{t('Invite member')}</h3>
              <form
                onSubmit={invite}
                className='flex flex-wrap items-end gap-3'
              >
                <div className='space-y-2'>
                  <Label htmlFor='invite-user'>{t('User ID')}</Label>
                  <Input
                    id='invite-user'
                    inputMode='numeric'
                    pattern='[1-9][0-9]*'
                    required
                    value={recipient}
                    onChange={(event) => setRecipient(event.target.value)}
                  />
                </div>
                <div className='space-y-2'>
                  <Label htmlFor='invite-role'>{t('Role')}</Label>
                  <select
                    id='invite-role'
                    className={selectClass}
                    value={role}
                    onChange={(event) =>
                      setRole(event.target.value as 'admin' | 'member')
                    }
                  >
                    <option value='member'>{t('Member')}</option>
                    {team.role === 'owner' && (
                      <option value='admin'>{t('Administrator')}</option>
                    )}
                  </select>
                </div>
                <Label className='flex min-h-11 items-center gap-2'>
                  <Checkbox
                    checked={canSpend}
                    disabled={busy}
                    onCheckedChange={setCanSpend}
                  />
                  {t('Allow spending')}
                </Label>
                <Button
                  type='submit'
                  disabled={
                    busy ||
                    !Number.isSafeInteger(recipientId) ||
                    recipientId <= 0
                  }
                >
                  {t('Invite member')}
                </Button>
              </form>
              {invitations.isError ? (
                <p role='alert'>{t('Request failed')}</p>
              ) : (
                <InviteRows
                  items={invitations.data ?? []}
                  outgoing={team.role === 'owner' ? 'owner' : 'admin'}
                  busy={busy}
                  onAction={(invite, action) =>
                    void run(() => teams.respondToInvite(scope, invite, action))
                  }
                />
              )}
              <Pager
                after={inviteAfter}
                last={invitations.data?.at(-1)?.id}
                full={invitations.data?.length === 100}
                change={setInviteAfter}
              />
            </section>
          )}
        </TabsContent>
        <TabsContent value='budget'>
          <TeamBudgetPanel
            scope={scope}
            team={team}
            members={members.data ?? []}
          />
        </TabsContent>
        <TabsContent value='keys'>
          <section className='space-y-3'>
            <div className='flex flex-wrap items-center justify-between gap-3'>
              <h3 className='font-medium'>{t('API keys')}</h3>
              {team.can_spend && (
                <Button
                  size='sm'
                  disabled={busy}
                  onClick={() =>
                    void run(async () => {
                      const key = await teams.issueTeamKey(scope, team.id)
                      if (teams.currentTeamScope(scope)) setSecret(key.secret)
                    })
                  }
                >
                  {t('Create API key')}
                </Button>
              )}
            </div>
            {secret && (
              <Alert>
                <AlertDescription>
                  <p>
                    {t(
                      'Copy this key now. It is shown only once and expires after 30 days.'
                    )}
                  </p>
                  <code className='block py-3 break-all'>{secret}</code>
                  <Button
                    variant='outline'
                    size='sm'
                    onClick={() => setSecret('')}
                  >
                    {t('Close')}
                  </Button>
                </AlertDescription>
              </Alert>
            )}
            {keys.isError ? (
              <p role='alert'>{t('Request failed')}</p>
            ) : (
              <div className='divide-y'>
                {keys.data?.map((key) => (
                  <div
                    key={key.id}
                    className='flex flex-wrap items-center justify-between gap-3 py-3 text-sm'
                  >
                    <span>
                      #{key.id} · {t('User ID')} {key.user_id} ·{' '}
                      {new Intl.DateTimeFormat(
                        toIntlLocale(i18n.resolvedLanguage ?? i18n.language),
                        { dateStyle: 'medium', timeStyle: 'short' }
                      ).format(key.expires_at * 1000)}
                    </span>
                    {key.revoked ? (
                      <Badge variant='outline'>{t('Revoked')}</Badge>
                    ) : (
                      <Button
                        size='sm'
                        variant='outline'
                        disabled={busy}
                        onClick={() =>
                          confirm({
                            label: t('Revoke'),
                            detail: `${t('API keys')} #${key.id}`,
                            run: () => teams.revokeTeamKey(scope, key.id),
                          })
                        }
                      >
                        {t('Revoke')}
                      </Button>
                    )}
                  </div>
                ))}
              </div>
            )}
            <Pager
              after={keyAfter}
              last={keys.data?.at(-1)?.id}
              full={keys.data?.length === 100}
              change={setKeyAfter}
            />
          </section>
        </TabsContent>
        {manager && (
          <TabsContent value='settings' className='space-y-8'>
            {manager && (
              <form
                className='flex flex-wrap items-end gap-3'
                onSubmit={(event) => {
                  event.preventDefault()
                  const reviewedName = name.trim()
                  if (!reviewedName || reviewedName === team.name || busy)
                    return
                  confirm({
                    label: t('Team name'),
                    detail:
                      team.name +
                      ' → ' +
                      reviewedName +
                      '. ' +
                      t(
                        'Renaming the team or transferring ownership invalidates existing team keys and pending invitations.'
                      ),
                    run: () => teams.renameTeam(scope, team, reviewedName),
                  })
                }}
              >
                <div className='min-w-48 flex-1 space-y-2'>
                  <Label htmlFor='team-name'>{t('Team name')}</Label>
                  <Input
                    id='team-name'
                    maxLength={100}
                    value={name}
                    onChange={(event) => setName(event.target.value)}
                  />
                </div>
                <Button
                  type='submit'
                  disabled={busy || !name.trim() || name.trim() === team.name}
                >
                  {t('Save')}
                </Button>
              </form>
            )}
            {team.role === 'owner' && (
              <Button
                variant='outline'
                disabled={busy}
                onClick={() =>
                  confirm({
                    label: t('Close team'),
                    detail: t(
                      'Closing this team immediately revokes all team access. Its records are retained.'
                    ),
                    run: () => teams.closeTeam(scope, team),
                  })
                }
              >
                {t('Close team')}
              </Button>
            )}
          </TabsContent>
        )}
      </Tabs>
    </div>
  )
}

function MemberRow({
  member,
  scope,
  team,
  busy,
  run,
  confirm,
}: {
  member: teams.Member
  scope: teams.TeamScope
  team: teams.Team
  busy: boolean
  run: (action: () => Promise<unknown>) => Promise<void>
  confirm: (value: Pending) => void
}) {
  const { t } = useTranslation()
  const [role, setRole] = useState<'admin' | 'member'>(
    member.role === 'admin' ? 'admin' : 'member'
  )
  const [spending, setSpending] = useState(member.can_spend)
  const self = member.user_id === scope.userId
  const editable =
    !self &&
    member.role !== 'owner' &&
    (team.role === 'owner' ||
      (team.role === 'admin' && member.role === 'member'))
  return (
    <div className='flex flex-wrap items-center justify-between gap-3 py-4 text-sm'>
      <div className='min-w-0 flex-1'>
        <p className='truncate font-medium'>
          {member.display_name ||
            member.username ||
            t('User ID {{id}}', { id: member.user_id })}
        </p>
        <p className='text-muted-foreground mt-1 text-xs'>
          {member.username ? `@${member.username} · ` : ''}
          {t('User ID {{id}}', { id: member.user_id })}
        </p>
      </div>
      {editable ? (
        <div className='flex flex-wrap items-center gap-3'>
          <select
            aria-label={`${t('Role')} ${member.user_id}`}
            className={selectClass}
            value={role}
            disabled={busy}
            onChange={(event) =>
              setRole(event.target.value as 'admin' | 'member')
            }
          >
            <option value='member'>{t('Member')}</option>
            {team.role === 'owner' && (
              <option value='admin'>{t('Administrator')}</option>
            )}
          </select>
          <Label className='flex min-h-11 items-center gap-2'>
            <Checkbox
              checked={spending}
              disabled={busy}
              onCheckedChange={setSpending}
            />
            {t('Allow spending')}
          </Label>
          <Button
            size='sm'
            disabled={
              busy || (role === member.role && spending === member.can_spend)
            }
            onClick={() =>
              void run(() =>
                teams.updateMember(scope, team.id, member, role, spending)
              )
            }
          >
            {t('Save')}
          </Button>
        </div>
      ) : (
        <span>
          {t(
            member.role === 'owner'
              ? 'Owner'
              : member.role === 'admin'
                ? 'Administrator'
                : 'Member'
          )}
        </span>
      )}
      <div className='flex flex-wrap gap-2'>
        {team.role === 'owner' && !self && (
          <Button
            size='sm'
            variant='outline'
            disabled={busy}
            onClick={() =>
              confirm({
                label: t('Transfer ownership'),
                detail: `${team.name} → ${member.user_id}. ${t('Renaming the team or transferring ownership invalidates existing team keys and pending invitations.')}`,
                run: () => teams.transferTeam(scope, team, member.user_id),
              })
            }
          >
            {t('Transfer ownership')}
          </Button>
        )}
        {(editable || (self && member.role !== 'owner')) && (
          <Button
            size='sm'
            variant='outline'
            disabled={busy}
            onClick={() =>
              confirm({
                label: t(self ? 'Leave team' : 'Remove member'),
                detail: `${team.name} · ${member.user_id}`,
                run: () => teams.removeMember(scope, team.id, member),
              })
            }
          >
            {t(self ? 'Leave team' : 'Remove')}
          </Button>
        )}
      </div>
    </div>
  )
}
