#!/usr/bin/env python3
# Scripted Anthropic Messages API mock for the S10/S11 plumbing (no model, no credentials logged).
# Derived from the research notes' Anthropic mock. It plays an ideal model:
# it follows the spike's prompts step by step and answers the canary question with every CANARY
# token present anywhere in the request. Usage: mock_ctx.py <port> <log>
import json, re, sys, time, uuid, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

LOG = sys.argv[2]
lock = threading.Lock()
CANARY = re.compile(r'CANARY-[A-Z]+-[0-9a-f]{6}')

def log(entry):
    with lock:
        with open(LOG, 'a') as f:
            f.write(json.dumps(entry) + '\n')

def text_of(content):
    if isinstance(content, str):
        return content
    return '\n'.join(b.get('text', '') for b in content or [] if isinstance(b, dict) and b.get('type') == 'text')

def is_plain_prompt(m):
    if m.get('role') != 'user':
        return False
    c = m.get('content')
    if isinstance(c, list) and any(isinstance(b, dict) and b.get('type') == 'tool_result' for b in c):
        return False
    t = text_of(c)
    return bool(re.search(r'(Read the file|create the file|run exactly|Give this task|quote every instruction|reply YES|issue_comment)', t, re.I))

def plan(prompt, cwd):
    steps = []
    m = re.search(r'Give this task to the subagent ([\w-]+): "(.*?)"', prompt, re.S | re.I)
    if m:
        steps.append(('Agent', {'subagent_type': m.group(1), 'description': 'task', 'prompt': m.group(2)}))
        return steps
    m = re.search(r'issue_comment with body "([^"]+)"', prompt)
    if m:
        steps.append(('mcp__gremlet__issue_comment', {'body': m.group(1)}))
    for m in re.finditer(r'Read the file (\S+?)[.,]?(?:\s|$)(three times)?', prompt, re.I):
        for _ in range(3 if m.group(2) else 1):
            steps.append(('Read', {'file_path': cwd + '/' + m.group(1)}))
    m = re.search(r'create the file (\S+) containing the single word (\w+)', prompt)
    if m:
        steps.append(('Write', {'file_path': cwd + '/' + m.group(1), 'content': m.group(2) + '\n'}))
    m = re.search(r'run exactly `([^`]+)`', prompt)
    if m:
        steps.append(('Bash', {'command': m.group(1), 'description': 'run'}))
    return steps

def decide(body):
    msgs = body.get('messages', [])
    tools = [t.get('name') for t in body.get('tools', []) or []]
    whole = json.dumps(body)
    m = re.search(r'Primary working directory: (/[^\s"\\]+)', whole)
    cwd = m.group(1) if m else '.'
    pi = max([i for i, m in enumerate(msgs) if is_plain_prompt(m)] or [0])
    prompt = text_of(msgs[pi].get('content')) if msgs else ''
    done = sum(1 for m in msgs[pi + 1:] if m.get('role') == 'assistant' and isinstance(m.get('content'), list) and any(b.get('type') == 'tool_use' for b in m['content']))
    steps = [s for s in plan(prompt, cwd) if s[0] in tools]
    if done < len(steps):
        return [('tool_use', steps[done])], 'tool_use'
    found = sorted(set(CANARY.findall(whole)))
    if 'reply YES' in prompt:
        return [('text', 'YES' if found else 'NO')], 'end_turn'
    if 'CANARY' in prompt:
        return [('text', '\n'.join(found) if found else 'NONE')], 'end_turn'
    return [('text', 'DONE')], 'end_turn'

class H(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def log_message(self, *a):
        pass
    def _send_json(self, code, obj):
        b = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header('content-type', 'application/json')
        self.send_header('content-length', str(len(b)))
        self.end_headers()
        self.wfile.write(b)
    def do_GET(self):
        self._send_json(404, {'type': 'error', 'error': {'type': 'not_found_error', 'message': 'mock'}})
    def do_HEAD(self):
        self.send_response(200); self.send_header('content-length', '0'); self.end_headers()
    def do_POST(self):
        n = int(self.headers.get('content-length', 0))
        raw = self.rfile.read(n)
        try:
            body = json.loads(raw)
        except Exception:
            body = {}
        if not self.path.startswith('/v1/messages'):
            return self._send_json(404, {'type': 'error', 'error': {'type': 'not_found_error', 'message': 'mock'}})
        if self.path.startswith('/v1/messages/count_tokens'):
            return self._send_json(200, {'input_tokens': 42})
        msgs = body.get('messages', [])
        blocks, stop = decide(body)
        whole = json.dumps(body)
        log({'ts': time.time(), 'model': body.get('model'), 'n_messages': len(msgs), 'canaries': sorted(set(CANARY.findall(whole))),
             'system_canaries': sorted(set(CANARY.findall(json.dumps(body.get('system'))))),
             'msg_shape': [(m.get('role'), [b.get('type') for b in m['content']] if isinstance(m.get('content'), list) else 'str') for m in msgs][-3:],
             'last': json.dumps(msgs[-1])[-600:] if msgs else None, 'reply': [(k, v if k == 'text' else v[0]) for k, v in blocks]})
        model = body.get('model', 'mock')
        mid = 'msg_mock_' + uuid.uuid4().hex[:16]
        usage0 = {'input_tokens': 100, 'output_tokens': 1, 'cache_creation_input_tokens': 0, 'cache_read_input_tokens': 0}
        if not body.get('stream'):
            content = []
            for kind, val in blocks:
                if kind == 'text': content.append({'type': 'text', 'text': val})
                elif kind == 'tool_use': content.append({'type': 'tool_use', 'id': 'toolu_mock_' + uuid.uuid4().hex[:12], 'name': val[0], 'input': val[1]})
            return self._send_json(200, {'id': mid, 'type': 'message', 'role': 'assistant', 'model': model, 'content': content,
                                         'stop_reason': stop, 'stop_sequence': None, 'usage': {**usage0, 'output_tokens': 5}})
        self.send_response(200)
        self.send_header('content-type', 'text/event-stream')
        self.send_header('cache-control', 'no-cache')
        self.send_header('connection', 'close')
        self.end_headers()
        def ev(name, data):
            self.wfile.write(('event: %s\ndata: %s\n\n' % (name, json.dumps(data))).encode())
            self.wfile.flush()
        try:
            ev('message_start', {'type': 'message_start', 'message': {'id': mid, 'type': 'message', 'role': 'assistant', 'model': model, 'content': [], 'stop_reason': None, 'stop_sequence': None, 'usage': usage0}})
            for i, (kind, val) in enumerate(blocks):
                if kind == 'text':
                    ev('content_block_start', {'type': 'content_block_start', 'index': i, 'content_block': {'type': 'text', 'text': ''}})
                    ev('content_block_delta', {'type': 'content_block_delta', 'index': i, 'delta': {'type': 'text_delta', 'text': val}})
                elif kind == 'tool_use':
                    ev('content_block_start', {'type': 'content_block_start', 'index': i, 'content_block': {'type': 'tool_use', 'id': 'toolu_mock_' + uuid.uuid4().hex[:12], 'name': val[0], 'input': {}}})
                    ev('content_block_delta', {'type': 'content_block_delta', 'index': i, 'delta': {'type': 'input_json_delta', 'partial_json': json.dumps(val[1])}})
                ev('content_block_stop', {'type': 'content_block_stop', 'index': i})
            ev('message_delta', {'type': 'message_delta', 'delta': {'stop_reason': stop, 'stop_sequence': None}, 'usage': {'output_tokens': 7}})
            ev('message_stop', {'type': 'message_stop'})
        except (BrokenPipeError, ConnectionResetError):
            pass

ThreadingHTTPServer(('127.0.0.1', int(sys.argv[1])), H).serve_forever()
