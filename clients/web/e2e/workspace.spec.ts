import { expect, test } from '@playwright/test'
import { first, login, second, service } from './fixture'

test('prepares a repeat-safe iteration on mobile without sending it', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 })
  const { failures, requests } = await service(page)
  await login(page)
  await page.getByRole('button', { name: 'Open chat' }).click()
  await page.getByRole('button', { name: /^\/iterate / }).click()
  await expect(page.getByRole('textbox', { name: 'Message' })).toHaveValue(/^\/iterate /)
  await expect(page.getByText(/Use repeat-safe fixtures only/)).toBeVisible()
  await expect(page.getByRole('button', { name: 'Send /iterate' })).toBeInViewport()
  expect(requests.some((req) => req.method === 'POST')).toBeFalsy()
  expect(failures).toEqual([])
  if (process.env.AIRSTRIKE_QA_SCREENSHOTS)
    await page.screenshot({ path: process.env.AIRSTRIKE_QA_SCREENSHOTS + '/360-iterate.png' })
})

test('navigates by keyboard, switches identity boundaries and preserves appearance', async ({
  page,
}) => {
  const { failures, requests } = await service(page)
  await login(page)
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await page.keyboard.press('Control+k')
  await page.getByRole('combobox', { name: 'Quick find' }).fill('Request cycle')
  await page.keyboard.press('Enter')
  await expect(page).toHaveURL(new RegExp('/cases/request$'))
  await page.goto('/#/targets/' + first + '/overview')
  await page.getByRole('button', { name: 'Appearance' }).click()
  for (const name of [
    'Material Dark',
    'Monokai Light',
    'Monokai Dark',
    'Solarized Light',
    'Solarized Dark',
    'Material Light',
  ]) {
    await page.getByRole('button', { name }).click()
    const transitions = await page
      .locator('.work-header .btn.primary')
      .evaluate(
        (button) =>
          button
            .getAnimations()
            .filter(
              (animation) =>
                animation instanceof CSSTransition &&
                animation.transitionProperty === 'background-color',
            ).length,
      )
    expect(transitions).toBe(0)
    await expect(page.locator('html')).toHaveAttribute(
      'data-theme',
      name.replace(' ', '-').toLowerCase(),
    )
  }
  await page.getByRole('button', { name: 'Solarized Dark' }).click()
  await page.getByRole('button', { name: 'Close' }).click()
  await page.getByRole('button', { name: /Switch Target/ }).click()
  await page.getByRole('option', { name: /Reader/ }).click()
  await expect(page).toHaveURL(new RegExp(second + '/overview$'))
  await expect(page.getByRole('button', { name: 'Start run' })).toBeDisabled()
  await expect(page.getByText('Document service')).toHaveCount(0)
  await page.reload()
  await expect(page.getByRole('heading', { name: 'Overview' })).toBeVisible()
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'solarized-dark')
  expect(requests.some((req) => req.method === 'POST')).toBeFalsy()
  expect(failures).toEqual([])
})

test('starts a pinned Campaign through preview and renders run output as text', async ({
  page,
}) => {
  const { failures, requests } = await service(page)
  await login(page)
  await page.getByRole('button', { name: 'Start run' }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByLabel('Campaign').selectOption('smoke')
  await dialog.getByLabel('Test Host').selectOption('lab')
  await expect(dialog.getByText('Plan preview')).toBeVisible()
  await dialog.getByRole('button', { name: 'Start run' }).click()
  await expect(page).toHaveURL(/runs\/new-run$/)
  const start = requests.find((req) => req.path.endsWith('/runs') && req.method === 'POST')
  expect(start?.data).toMatchObject({
    scope: { campaign: 'smoke', host: 'lab' },
    digest: 'reviewed-plan',
  })
  await page.goto('/#/targets/' + first + '/runs/first-run/job')
  await page.getByText('Logs', { exact: true }).first().click()
  await expect(page.getByText('<script>inert()</script>', { exact: true })).toBeVisible()
  expect(failures).toEqual([])
})

for (const width of [360, 1440])
  test('keeps all workspaces usable at ' + width + 'px', async ({ page }) => {
    await page.setViewportSize({ width, height: 860 })
    const { failures } = await service(page)
    await login(page)
    for (const path of [
      'overview',
      'hosts',
      'matrix',
      'cases',
      'campaigns',
      'runs',
      'results',
      'incidents',
      'chat',
      'agents',
      'programs',
      'settings',
      'settings/access',
      'settings/revisions',
    ]) {
      await page.goto('/#/targets/' + first + '/' + path)
      await page.locator('main h1').first().waitFor()
      await page.evaluate(() => document.fonts.ready)
      await expect(page.getByText('This view could not load')).toHaveCount(0)
      if (process.env.AIRSTRIKE_QA_SCREENSHOTS) {
        await page.screenshot({
          path:
            process.env.AIRSTRIKE_QA_SCREENSHOTS +
            '/' +
            width +
            '-' +
            path.replaceAll('/', '-') +
            '.png',
          animations: 'disabled',
        })
      }
      const overflow = await page.evaluate(
        () => document.documentElement.scrollWidth - window.innerWidth,
      )
      expect.soft(overflow, path + ' page overflow').toBeLessThanOrEqual(0)
    }
    expect(failures).toEqual([])
  })
