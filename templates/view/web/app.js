import { connect } from './witty.js'

const show = (g) => {
  document.getElementById('greeting').textContent = g.text
  document.getElementById('times').textContent = `${g.times} so far`
}

const host = await connect()
document.documentElement.dataset.mode = host.hello.theme.mode
host.on('theme.changed', (theme) => (document.documentElement.dataset.mode = theme.mode))

show(await host.call('hello'))
document.getElementById('say').addEventListener('click', async () => {
  try {
    show(await host.call('sayHello'))
  } catch (e) {
    await host.notify(e.message, 'error')
  }
})
