// SPDX-License-Identifier: AGPL-3.0-or-later
const readline = require('node:readline');
const util = require('node:util');
const write = process.stdout.write.bind(process.stdout);
const send = value => write(JSON.stringify(value) + '\n');
let sequence = 0, started = false;
const pending = new Map();
const browser = Object.fromEntries(['navigate', 'click', 'type', 'read'].map(action => [action, params => new Promise((resolve, reject) => {
  const id = ++sequence; pending.set(id, {resolve, reject}); send({type: 'rpc', id, action, params});
})]));
const lines = readline.createInterface({input: process.stdin, crlfDelay: Infinity});
lines.on('line', async line => {
  try {
    const message = JSON.parse(line);
    if (started) {
      const request = pending.get(message.id);
      if (!request) throw new Error('script.protocol');
      pending.delete(message.id); message.error ? request.reject(new Error(message.error)) : request.resolve(message.value);
      return;
    }
    started = true;
    for (const name of ['log', 'info', 'warn', 'error', 'debug']) console[name] = (...args) => send({type: 'log', text: util.format(...args) + '\n'});
    const context = {inputs: message.inputs, profile: message.profile, browser};
    const AsyncFunction = Object.getPrototypeOf(async function(){}).constructor;
    const run = new AsyncFunction('context', 'require', message.source + '\nreturn await main(context);');
    const value = await run(context, require);
    send({type: 'result', value: value === undefined ? {} : value});
    await new Promise(resolve => write('', resolve));
    process.exit(0);
  } catch (error) {
    send({type: 'log', text: String(error)});
    await new Promise(resolve => write('', resolve));
    process.exit(1);
  }
});
lines.on('close', () => process.exit(1));
