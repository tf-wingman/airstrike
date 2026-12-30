import { expect, test } from '@playwright/test'
import { login, service } from './fixture'

test('use all values generates supported rows and a single saved tick launches its own command', async ({
  page,
}) => {
  const { failures, requests } = await service(
    page,
    [],
    (plan) => {
      const config = { os: 'test', format: plan.scope.when.format?.[0] ?? 'PDF' }
      return {
        ...plan,
        assignments: plan.assignments.map((job) => ({ ...job, config })),
        obligations: plan.obligations.map((check) => ({ ...check, config })),
      }
    },
    (definition) => {
      definition.dimensions.push({ key: 'format', name: 'Format', values: ['PDF', 'HTML', 'SVG'] })
      definition.matrices = [
        {
          key: 'exports',
          name: 'Export',
          description: 'Printable documents',
          dimensions: ['os', 'format'],
          values: { format: ['PDF'] },
          profiles: [{ name: 'Documents', when: { os: ['test'], format: ['PDF', 'HTML'] } }],
          columns: ['behavior:ack'],
          variants: [
            { config: { os: 'test', format: 'PDF' }, cells: { 'behavior:ack': 'required' } },
          ],
        },
      ]
      definition.cases[0].steps[0].task = {
        kind: 'command_map',
        routes: [
          { command: 'print-pdf', when: { format: ['PDF'] } },
          { command: 'render-html', when: { format: ['HTML'] } },
        ],
      }
    },
  )
  await login(page)
  await page.getByRole('link', { name: 'Spec Matrices' }).click()
  await page.getByRole('button', { name: 'Specification', exact: true }).click()
  await page.getByRole('button', { name: 'Edit matrix' }).click()
  const editor = page.getByRole('dialog')
  await editor.locator('summary').filter({ hasText: 'Format' }).click()
  await editor.getByRole('button', { name: 'Use all values' }).click()
  await expect(editor.getByText('2 configurations', { exact: true })).toBeVisible()
  await expect(editor.getByRole('table').getByText('SVG')).toHaveCount(0)
  await editor.getByRole('button', { name: 'Save changes' }).click()
  await expect(page.getByText('Working revision 2')).toBeVisible()
  const row = page.getByRole('checkbox', { name: /Acknowledge request .*format=HTML/ })
  await expect(row).not.toBeChecked()
  await expect(
    page.getByRole('checkbox', { name: /Acknowledge request .*format=PDF/ }),
  ).toBeChecked()
  await row.click()
  await page.getByRole('button', { name: 'Save changes' }).click()
  await expect(page.getByText('Working revision 3')).toBeVisible()
  await page.getByRole('button', { name: /Run configuration .*format=HTML/ }).click()
  const dialog = page.getByRole('dialog', { name: 'Start run' })
  await expect(dialog.getByText('One saved row')).toBeVisible()
  await dialog.locator('.launch-jobs summary').click()
  await expect(dialog.getByText(/Command binding · render-html/)).toBeVisible()
  await dialog.getByRole('button', { name: 'Start run', exact: true }).click()
  await expect(page).toHaveURL(/runs\/new-run/)
  expect(
    requests.filter((r) => r.method === 'POST' && r.path.endsWith('/runs')).map((r) => r.data),
  ).toMatchObject([
    {
      scope: { matrix: 'exports', when: { os: ['test'], format: ['HTML'] } },
      digest: 'reviewed-plan',
    },
  ])
  expect(failures).toEqual([])
})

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
  const matrices = page.getByRole('link', { name: 'Spec Matrices' })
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
  await page.getByRole('link', { name: 'Test Cases' }).click()
  await expect(page.getByRole('heading', { name: 'Test Cases' })).toBeVisible()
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
