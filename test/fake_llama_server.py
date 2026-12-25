"""llama-server simulado para la prueba de interfaz: /health y /v1/chat/completions con llamadas previsibles."""
import json, re, sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, data):
        body = json.dumps(data).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        self.reply({"status": "ok"})

    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
        messages = payload["messages"]
        last = messages[-1]
        user = next((m["content"] for m in reversed(messages) if m["role"] == "user"), "")
        audio = (re.search(r"audio activo = (.+?)(?: · |$)", user, re.M) or [None, None])[1]
        if "se cuelga" in user:
            time.sleep(60)
        if last["role"] == "tool":
            previous = messages[-2].get("tool_calls", [{}])[0].get("function", {}).get("name", "")
            if "convert" in previous:
                message = {"role": "assistant", "content": "Listo: lo he convertido a WAV de 16 kHz. Ya puedes escucharlo o abrirlo en el editor."}
            else:
                duration = (re.search(r'"duration":\s*([\d.]+)', last["content"]) or [None, "0"])[1]
                message = {"role": "assistant", "content": f"El audio activo dura {float(duration):.1f} segundos y tiene buena señal."}
        elif re.search("convierte", user, re.I) and audio:
            message = {"role": "assistant", "content": "", "tool_calls": [{"id": "c2", "type": "function", "function": {"name": "voice_convert_audio", "arguments": json.dumps({"input_path": audio, "profile": "wav_16k", "name": "voxi_16k"})}}]}
        elif re.search("analiza|dura", user, re.I) and audio:
            message = {"role": "assistant", "content": "", "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "voice_analyze_audio", "arguments": json.dumps({"path": audio})}}]}
        else:
            message = {"role": "assistant", "content": "¡Hola! Soy Voxi."}
        self.reply({"choices": [{"message": message}]})

ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
