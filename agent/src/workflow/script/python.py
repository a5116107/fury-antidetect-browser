# SPDX-License-Identifier: AGPL-3.0-or-later
import asyncio
import inspect
import json
import sys

wire = sys.stdout

def send(value):
    wire.write(json.dumps(value, ensure_ascii=False) + '\n')
    wire.flush()

class Log:
    def write(self, text):
        if text:
            send(dict(type='log', text=text))
        return len(text)
    def flush(self):
        pass

class Browser:
    sequence = 0
    def call(self, action, params):
        self.sequence += 1
        send(dict(type='rpc', id=self.sequence, action=action, params=params))
        response = json.loads(sys.stdin.readline())
        if response.get('id') != self.sequence:
            raise RuntimeError('script.protocol')
        if response.get('error'):
            raise RuntimeError(response['error'])
        return response.get('value')
    def navigate(self, params):
        return self.call('navigate', params)
    def click(self, params):
        return self.call('click', params)
    def type(self, params):
        return self.call('type', params)
    def read(self, params):
        return self.call('read', params)

try:
    message = json.loads(sys.stdin.readline())
    sys.stdout = Log()
    sys.stderr = Log()
    namespace = dict(__name__='__fury_script__')
    exec(compile(message['source'], '<fury-script>', 'exec'), namespace)
    value = namespace['main'](dict(inputs=message['inputs'], profile=message['profile'], browser=Browser()))
    if inspect.isawaitable(value):
        value = asyncio.run(value)
    send(dict(type='result', value={} if value is None else value))
except BaseException as error:
    send(dict(type='log', text=str(error)))
    sys.exit(1)
