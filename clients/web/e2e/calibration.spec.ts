import { expect, test } from '@playwright/test'
import { calibration, judged, reference } from '../src/features/execution/tests/judge'
import type { ReferenceInput } from '../src/generated'
import { first, login, principal, service } from './fixture'

test('reviews a provisional grade on demand and corrects its human reference without changing the verdict', async ({
  page,
}) => {
  const run = judged()
  run.assessment.digest = 'a'.repeat(64)
  run.target_id = run.plan.target_id = first
  const { failures, requests } = await service(page, [run])
  const previous = reference(run)
  let current = previous
  let reads = 0
  const submissions: ReferenceInput[] = []
  const queries: string[][] = []
  await page.route(
    '**/api/v1/targets/' + first + '/runs/' + run.id + '/calibration**',
    async (route) => {
      const request = route.request()
      const url = new URL(request.url())
      if (request.headers().authorization !== 'Bearer browser-fixture')
        failures.push('Missing bearer header')
      if (url.pathname.endsWith('/history')) {
        queries.push([url.searchParams.get('key') ?? '', url.searchParams.get('trial_id') ?? ''])
        return route.fulfill({ json: [current] })
      }
      if (request.method() === 'POST') {
        if (!request.headers()['idempotency-key']) failures.push('Missing request key')
        const input = request.postDataJSON() as ReferenceInput
        submissions.push(input)
        current = { ...previous, ...input, id: 'corrected', reviewer_id: principal }
        return route.fulfill({ json: current })
      }
      reads++
      return route.fulfill({ json: calibration(run, [current]) })
    },
  )
  const capture = async (name: string) => {
    if (process.env.AIRSTRIKE_QA_SCREENSHOTS)
      await page.screenshot({ path: process.env.AIRSTRIKE_QA_SCREENSHOTS + '/' + name + '.png' })
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  }
  await login(page)
  await page.goto('/#/targets/' + first + '/results/' + run.id)
  const open = page.getByRole('button', { name: /Judge calibration/ })
  await expect(open).toBeVisible()
  expect(reads).toBe(0)
  await open.click()
  await expect(page.getByText('1 / 1 human passes')).toBeVisible()
  expect(queries).toHaveLength(0)
  await capture('1440-calibration')
  await page.setViewportSize({ width: 360, height: 800 })
  await open.evaluate((element) => element.scrollIntoView({ block: 'center' }))
  await capture('360-calibration')
  await page.getByRole('button', { name: 'Review grade' }).click()
  const drawer = page.getByRole('dialog')
  await expect(
    drawer.getByText('Requests usually take one business day to process.'),
  ).toBeInViewport()
  await expect(drawer.getByText(run.plan.definition.behaviors[0].check.rubric)).toHaveCount(1)
  await expect(drawer.getByText('No acknowledgement.')).toBeHidden()
  await expect(drawer.getByText(run.assessment.digest)).toBeHidden()
  await expect(drawer.getByLabel('Human decision')).toBeInViewport()
  await expect(drawer.getByText(previous.reason)).toBeVisible()
  expect(queries).toHaveLength(0)
  await drawer.getByRole('button', { name: 'Show history' }).click()
  await expect(drawer.getByRole('heading', { name: 'Reference history' })).toBeVisible()
  expect(queries).toEqual([['check', 'trial']])
  await drawer.getByRole('button', { name: 'Hide history' }).click()
  await drawer.getByLabel('Human decision').selectOption('fail')
  const submit = drawer.getByRole('button', { name: 'Correct reference' })
  await expect(submit).toBeDisabled()
  const reason = 'Response failed to acknowledge the request.'
  await drawer.getByLabel('Reason').fill(reason)
  await expect(submit).toBeInViewport({ ratio: 1 })
  await capture('360-reference')
  await page.setViewportSize({ width: 1440, height: 900 })
  await expect(submit).toBeInViewport({ ratio: 1 })
  await capture('1440-reference')
  await submit.click()
  await expect(drawer).not.toBeVisible()
  await expect(page.getByText('0 / 1 human failures')).toBeVisible()
  await expect(page.getByText('Agreements 1')).toBeVisible()
  expect(submissions).toEqual([
    {
      assessment_digest: run.assessment.digest,
      key: 'check',
      trial_id: 'trial',
      attempt_id: 'attempt',
      verdict: 'fail',
      reason,
      previous_id: previous.id,
    },
  ])
  await expect(page.getByText('Provisional grade', { exact: true })).toBeVisible()
  await expect(
    page.getByRole('table', { name: 'Obligation decisions' }).getByText('Fail', { exact: true }),
  ).toBeVisible()
  expect(requests.filter((entry) => entry.method !== 'GET')).toEqual([])
  expect(failures).toEqual([])
})
