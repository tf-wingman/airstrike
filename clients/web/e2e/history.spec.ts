import { expect, test } from '@playwright/test'
import { sample } from '../src/features/execution/tests/run'
import { first, login, service } from './fixture'

test('follows older evidence and open jobs across 227 runs without fetching the entire history', async ({
  page,
}) => {
  const older = Array.from({ length: 226 }, (_, i) => {
    const run = sample('0194403d-3000-729d-8bc8-' + String(i).padStart(12, '0'))
    run.target_id = run.plan.target_id = first
    run.plan.scope.campaign = 'older'
    run.actor = 'Operator ' + i
    return run
  })
  const paused = older[225]
  paused.status = 'stopped'
  paused.finished_at = null
  const selected = older[224]
  const { failures, requests } = await service(page, older)
  await login(page)
  await expect(page.getByText('50 most recent runs loaded')).toBeVisible()
  expect(
    requests.some((r) => r.path.endsWith('/events') && r.query.get('tail') === 'true'),
  ).toBeTruthy()
  expect(
    requests.some((r) => r.path.endsWith('/runs') && r.query.get('open') === 'true'),
  ).toBeTruthy()
  expect(requests.filter((r) => r.query.has('before'))).toHaveLength(0)
  await page.keyboard.press('Control+k')
  await page.getByRole('combobox', { name: 'Quick find' }).fill(selected.id)
  await page.keyboard.press('Enter')
  await expect(page.getByRole('heading', { name: 'Run 00000224' })).toBeVisible()
  await page.getByRole('button', { name: 'Frozen matrix' }).click()
  await expect(page.getByLabel('Matrix revision')).toHaveValue(selected.id)
  await page.goto('/#/targets/' + first + '/results/' + selected.id)
  await expect(page.getByRole('combobox', { name: 'Run', exact: true })).toHaveValue(selected.id)
  await page.goto('/#/targets/' + first + '/runs')
  await page.getByRole('button', { name: 'View all open runs' }).click()
  await expect(page.getByRole('link', { name: /Operator 225/ })).toBeVisible()
  await page.getByRole('button', { name: 'Back to history' }).click()
  await page.getByRole('searchbox').fill(selected.id)
  await expect(page.getByText('No matches in loaded runs')).toBeVisible()
  for (const n of [50, 100, 150, 200]) {
    await expect(page.getByText(n + ' most recent runs loaded')).toBeVisible()
    await page.getByRole('button', { name: 'Load older runs' }).click()
  }
  await expect(page.getByRole('link', { name: /Operator 224/ })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Load older runs' })).toHaveCount(0)
  expect(requests.filter((r) => r.query.has('before')).map((r) => r.query.get('before'))).toEqual(
    [48, 98, 148, 198].map((index) => older[index].id),
  )
  expect(requests.some((r) => r.method !== 'GET')).toBeFalsy()
  expect(failures).toEqual([])
})
