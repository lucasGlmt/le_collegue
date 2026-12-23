import { cleanup, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import type { Mission } from './api/client'
import { App } from './App'

/** A fake server: what it answers, and the changes it was asked. */
let loggedIn: boolean
let mission: Mission
let received: unknown[]
let failure: { status: number; code: string } | null

const json = (status: number, body: unknown) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': 'application/json' },
  })

async function answer(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const request = new Request(new URL(input instanceof Request ? input.url : input, location.href), {
    ...(input instanceof Request ? { method: input.method, body: await input.text() || undefined } : {}),
    ...init,
  })
  const { pathname } = new URL(request.url)
  const body = request.method === 'POST' ? await request.json() : null

  if (pathname === '/session') {
    if (request.method === 'POST') {
      if (body.password !== 'right') return json(401, { code: 'wrong_password', message: 'no' })
      loggedIn = true
    }
    if (request.method === 'DELETE') loggedIn = false
    else if (!loggedIn) return json(401, { code: 'unauthorized', message: 'no' })
    return new Response(null, { status: 204 })
  }
  if (!loggedIn) return json(401, { code: 'unauthorized', message: 'no' })
  if (request.method === 'POST') {
    received.push(body)
    if (failure) return json(failure.status, { code: failure.code, message: 'no' })
    mission = { ...mission, state: { type: 'ready' } }
    return json(200, mission)
  }
  if (pathname === '/api/v1/colleagues') return json(200, [{ id: 'c', name: 'Ada' }])
  if (pathname === '/api/v1/missions') return json(200, [mission])
  if (pathname === '/api/v1/missions/m') return json(200, mission)
  if (pathname === '/api/v1/missions/m/journal') {
    const from = Number(new URL(request.url).searchParams.get('from'))
    const limit = Number(new URL(request.url).searchParams.get('limit'))
    const entries = Array.from({ length: limit }, (_, index) => ({
      position: from + index,
      at: '2026-12-23T10:00:00Z',
      event: { type: 'human_asked', question: `question ${from + index}` },
    }))
    return json(200, { entries, next: null })
  }
  return json(404, { code: 'unknown_mission', message: 'no' })
}

beforeEach(() => {
  loggedIn = true
  received = []
  failure = null
  mission = {
    id: 'm',
    colleague_id: 'c',
    objective: 'Veille',
    status: 'active',
    running: true,
    journal_len: 5,
    state: { type: 'awaiting_approval', request: 4, skill: 'replace_file', input: 'a.txt\n<b>x</b>' },
  }
  window.history.replaceState(null, '', '/')
  vi.stubGlobal('fetch', vi.fn(answer))
})

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

test('a session is needed, and can be closed', async () => {
  loggedIn = false
  render(<App />)
  await userEvent.type(await screen.findByLabelText('Mot de passe'), 'wrong{Enter}')
  await screen.findByText('Mot de passe incorrect.')

  await userEvent.clear(screen.getByLabelText('Mot de passe'))
  await userEvent.type(screen.getByLabelText('Mot de passe'), 'right{Enter}')
  await screen.findByText('Veille')

  await userEvent.click(screen.getByText('Se déconnecter'))
  await screen.findByLabelText('Mot de passe')
  expect(screen.queryByText('Veille')).toBeNull()
})

test('the end of the session leads to the login page', async () => {
  render(<App />)
  const approve = await screen.findByText('Approuver')
  loggedIn = false
  await userEvent.click(approve)
  await screen.findByLabelText('Mot de passe')
})

test('what is approved is displayed as it is, and identified', async () => {
  render(<App />)
  await screen.findByText((_, element) => element?.textContent === 'a.txt\n<b>x</b>')
  await userEvent.click(screen.getByText('Approuver'))
  await waitFor(() => expect(screen.queryByText('Approuver')).toBeNull())
  expect(received).toEqual([{ type: 'approve', request: 4 }])
})

test('a refusal can be explained', async () => {
  render(<App />)
  await userEvent.click(await screen.findByText('Refuser…'))
  await userEvent.type(screen.getByLabelText(/Raison/), 'Garde ma note{Enter}')
  await waitFor(() =>
    expect(received).toEqual([{ type: 'deny', request: 4, reason: 'Garde ma note' }]),
  )
})

test('a question is answered', async () => {
  mission = { ...mission, state: { type: 'awaiting_answer', request: 2, question: 'Quel jour ?' } }
  render(<App />)
  await screen.findByText('Quel jour ?')
  await userEvent.type(screen.getByLabelText('Ta réponse'), 'Lundi')
  await userEvent.click(screen.getByText('Répondre'))
  await waitFor(() =>
    expect(received).toEqual([{ type: 'answer', request: 2, answer: 'Lundi' }]),
  )
})

test('failures are explained', async () => {
  failure = { status: 409, code: 'outdated_request' }
  render(<App />)
  await userEvent.click(await screen.findByText('Approuver'))
  await screen.findByText('La demande a changé : relis-la avant de répondre.')
})

test('a long journal is read from its end', async () => {
  mission = { ...mission, journal_len: 120, state: { type: 'ready' } }
  window.history.replaceState(null, '', '/missions/m')
  render(<App />)
  const questions = () => screen.queryAllByText(/^question/).map(({ textContent }) => textContent)

  await waitFor(() => expect(questions()).toHaveLength(20))
  expect(questions()[0]).toBe('question 119')
  await userEvent.click(screen.getByText('Voir plus ancien'))
  await waitFor(() => expect(questions()).toHaveLength(70))
  await userEvent.click(screen.getByText('Voir plus ancien'))
  await waitFor(() => expect(questions()).toHaveLength(120))
  expect(questions()[119]).toBe('question 0')
  expect(screen.queryByText('Voir plus ancien')).toBeNull()
})
