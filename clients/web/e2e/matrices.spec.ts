import { expect, test } from '@playwright/test'
import { login, service } from './fixture'

test('edits a specification without losing a draft or rewriting accepted evidence', async ({
  page,
}) => {
  const { failures, requests } = await service(page, [], undefined, (definition) => {
    definition.matrices = [
      {
        key: 'delivery',
        name: 'Delivery',
        description: 'Request receipts',
        dimensions: ['os'],
        values: {},
        columns: ['behavior:ack'],
        variants: [{ config: { os: 'test' }, cells: { 'behavior:ack': 'required' } }],
      },
    ]
  })
  await login(page)
  const matrices = page.getByRole('link', { name: 'Spec matrices' })
  await matrices.click()
  const result = page.getByRole('button', { name: /Acknowledge request · os=test · Fail/ })
  await result.click()
  await page.getByRole('button', { name: 'Step logs' }).click()
  await expect(page.getByText('<script>inert()</script>', { exact: true })).toBeVisible()
  await page.getByRole('button', { name: 'Done' }).click()
  await page.getByRole('button', { name: 'Specification' }).click()
  const tick = page.getByRole('checkbox', { name: /Acknowledge request · os=test/ })
  await expect(tick).toBeChecked()
  await tick.click()
  await page.getByRole('link', { name: 'Test cases' }).click()
  await expect(page.getByRole('heading', { name: 'Test cases' })).toBeVisible()
  await matrices.click()
  await expect(tick).not.toBeChecked()
  await page.getByRole('button', { name: 'Start run' }).click()
  await expect(page.getByText(/Unsaved Spec Matrix changes/)).toBeVisible()
  await page.keyboard.press('Escape')
  await page.getByRole('button', { name: 'Save changes' }).click()
  await expect(page.getByText('Working revision 2')).toBeVisible()
  await expect(tick).not.toBeChecked()
  await page.getByRole('button', { name: 'Execution' }).click()
  await expect(result).toBeVisible()
  expect(requests.filter((r) => r.method === 'PUT').map((r) => r.data)).toMatchObject([
    {
      revision: 1,
      definition: { matrices: [{ variants: [{ cells: { 'behavior:ack': 'off' } }] }] },
    },
  ])
  expect(requests.some((r) => r.method === 'POST' && r.path.endsWith('/runs'))).toBe(false)
  expect(failures).toEqual([])
})
