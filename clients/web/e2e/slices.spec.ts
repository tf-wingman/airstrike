import { expect, test } from '@playwright/test'
import type { Plan } from '../src/generated'
import { service, login } from './fixture'

test.use({ locale: 'en-US' })

function largeGrid(plan: Plan): Plan {
  const slice = plan.scope.slice
  if (!slice) return { ...plan, truncated: true, assignments: [] }
  const total = 1048576
  const first = (slice.number - 1) * slice.rows + 1
  const last = Math.min(total, first + slice.rows - 1)
  const slices = Math.ceil(total / slice.rows)
  return {
    ...plan,
    configuration_range: { first, last, total, slices },
    digest: 'selected-' + slice.number,
    warnings: [
      `Configuration slice ${slice.number} of ${slices} covers rows ${first}–${last} of ${total} before exclusions. Counts apply to this slice only.`,
    ],
  }
}

test('review a single slice of a million-row grid while retaining the campaign and host', async ({
  page,
}) => {
  const { failures, requests } = await service(page, [], largeGrid)
  await login(page)
  await page.getByRole('button', { name: 'Start run' }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByLabel('Campaign').selectOption('smoke')
  await dialog.getByLabel('Test Host').selectOption('lab')
  await expect(dialog.getByRole('button', { name: 'Start run' })).toBeDisabled()
  await dialog.getByRole('button', { name: 'Preview slice 1 with 64 rows' }).click()
  const number = dialog.getByLabel('Slice number')
  await expect(number).toBeFocused()
  await number.fill('16384')
  await expect(
    dialog.getByText(/Configuration rows 1,048,513–1,048,576 of 1,048,576/),
  ).toBeVisible()
  const capture = async (key: string) => {
    if (process.env.AIRSTRIKE_QA_SCREENSHOTS)
      await page.screenshot({ path: process.env.AIRSTRIKE_QA_SCREENSHOTS + '/' + key + '.png' })
    expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true)
  }
  await capture('1440-slice')
  await page.setViewportSize({ width: 360, height: 800 })
  await number.scrollIntoViewIfNeeded()
  const start = dialog.getByRole('button', { name: 'Start slice 16384' })
  await expect(start).toBeInViewport({ ratio: 1 })
  await capture('360-slice')
  await dialog.getByLabel('Coverage').selectOption('pairwise')
  await expect(dialog.getByText(/Pairwise coverage needs/)).toBeInViewport({ ratio: 1 })
  await expect(dialog.getByRole('button', { name: 'Start slice' })).toBeDisabled()
  await dialog.getByLabel('Coverage').selectOption('')
  await expect(number).toHaveValue('16384')
  await dialog.getByText(/Cases and filters/).click()
  await expect(dialog.getByText(/Configuration rows 1,048,513–1,048,576/)).toBeVisible()
  await capture('360-slice-preview')
  const starts = () =>
    requests.filter((entry) => entry.method === 'POST' && entry.path.endsWith('/runs'))
  expect(starts()).toHaveLength(0)
  await start.click()
  await expect(page).toHaveURL(/runs\/new-run$/)
  expect(starts()).toHaveLength(1)
  expect(starts()[0].data).toMatchObject({
    digest: 'selected-16384',
    scope: { host: 'lab', campaign: 'smoke', slice: { number: 16384, rows: 64 } },
  })
  await page.getByRole('button', { name: 'Results', exact: true }).click()
  await expect(page.getByText(/Coverage applies to this slice only/)).toBeVisible()
  expect(failures).toEqual([])
})
