"""Real Chromium qualification for the local Launch Desk; synthetic notes only."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import hashlib
import json
from pathlib import Path
from threading import Thread

from playwright.sync_api import expect, sync_playwright

ROOT = Path(__file__).resolve().parents[1] / "docs"
KEY = "profit-nova:launch-desk:v1"
FILES = {
    "/launch-desk.html": "text/html; charset=utf-8",
    "/assets/site.css": "text/css",
    "/assets/launch-desk.css": "text/css",
    "/assets/launch-desk.js": "text/javascript",
    "/assets/nova.svg": "image/svg+xml",
    "/assets/chevron.svg": "image/svg+xml",
}


def stored(page):
    return page.evaluate("(key) => localStorage.getItem(key)", KEY)


def snapshot(page):
    return page.evaluate("""() => ({
      values:['price','rate','fixed','receipt-date','receipt-amount'].map(id=>document.getElementById(id).value),
      verified:document.getElementById('receipt-verified').checked,
      gates:[...document.querySelectorAll('[data-gate]')].map(el=>el.checked)
    })""")


def export(page):
    with page.expect_download() as event:
        page.locator("#export-local").click()
    download = event.value
    assert download.suggested_filename == "profit-nova-launch-notes.json"
    raw = download.path().read_bytes()
    download.delete()
    return raw


def choose(page, raw, *, filename="fixture.json", confirm=None):
    with page.expect_file_chooser() as event:
        page.locator("#import-local").click()
    chooser = event.value
    payload = {"name": filename, "mimeType": "application/json", "buffer": raw}
    if confirm is None:
        chooser.set_files(payload)
    else:
        def handle(dialog):
            assert "Replace the launch notes in this tab" in dialog.message
            dialog.accept() if confirm else dialog.dismiss()
        page.once("dialog", handle)
        with page.expect_event("dialog"):
            chooser.set_files(payload)


def main():
    files = {path: (ROOT / path.lstrip("/")).read_bytes() for path in FILES}

    class DeskHandler(BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path not in files:
                self.send_error(404)
                return
            content = files[self.path]
            self.send_response(200)
            self.send_header("Content-Type", FILES[self.path])
            self.send_header("Content-Length", str(len(content)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(content)

        def log_message(self, *_):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 0), DeskHandler) as server:
        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        origin = f"http://127.0.0.1:{server.server_port}"
        errors = []
        cases = []
        try:
            with sync_playwright() as playwright:
                browser = playwright.chromium.launch(headless=True)

                def open_desk(width=1280, height=900, denied=False, date_fixture=False):
                    ctx = browser.new_context(viewport={"width": width, "height": height}, accept_downloads=True)
                    # Serve only exact reviewed source files; external requests,
                    # accounts, payment providers and local user profiles are excluded.
                    allowed = {origin + route for route in FILES}
                    ctx.route("**/*", lambda route: route.continue_()
                              if route.request.url in allowed else route.abort())
                    if date_fixture:
                        ctx.add_init_script("""
                          const OriginalDate=Date;
                          let current=new OriginalDate(2025,11,31,23,59).getTime();
                          window.__setFixtureDate=(year,month,day)=>{
                            current=new OriginalDate(year,month-1,day,0,1).getTime();
                          };
                          window.Date=class extends OriginalDate {
                            constructor(...args){super(...(args.length?args:[current]));}
                            static now(){return current;}
                          };
                        """)
                    if denied:
                        ctx.add_init_script("""
                          for(const method of ['getItem','setItem','removeItem']){
                            const original=Storage.prototype[method];
                            Storage.prototype[method]=function(key,...args){
                              if(this===localStorage && key==='profit-nova:launch-desk:v1')
                                throw new DOMException('Synthetic storage denial','SecurityError');
                              return original.call(this,key,...args);
                            };
                          }
                        """)
                    page = ctx.new_page()
                    page.set_default_timeout(15000)
                    page.on("pageerror", lambda error: errors.append(str(error)))
                    page.goto(origin + "/launch-desk.html")
                    expect(page.locator("#import-local")).to_be_enabled()
                    expect(page.locator("#export-local")).to_be_enabled()
                    return ctx, page

                ctx, page = open_desk()
                try:
                    page.locator("#price").fill("7.00")
                    page.locator("#rate").fill("2.50")
                    page.locator("#fixed").fill("0.30")
                    page.locator("#receipt-date").fill("2025-01-15")
                    page.locator("#receipt-amount").fill("12.34")
                    page.locator("#receipt-verified").check()
                    page.locator("[data-gate=prepare]").check()
                    expect(page.locator("#net")).to_have_text("$6.17")
                    original_bytes = export(page)
                    original = json.loads(original_bytes)
                    assert original["forecast"] == {
                        "priceCents": 700, "processorRateBps": 250, "processorFixedCents": 30,
                    }
                    assert original["gates"] == ["prepare"]
                    assert original["receipt"]["amountCents"] == 1234
                    assert stored(page) is None
                    cases.append("actual desktop export without local persistence")
                finally:
                    ctx.close()

                # The narrow mobile-sized viewport must expose the actual picker
                # and both persistence controls, with real Chromium scrolling.
                ctx, page = open_desk(390, 844)
                try:
                    page.locator("#price").fill("9.00")
                    page.locator("[data-gate=offer]").check()
                    page.locator("#save-local").click()
                    stable_bytes = stored(page)
                    assert json.loads(stable_bytes)["forecast"]["priceCents"] == 900
                    page.locator("#price").fill("11.00")
                    before = snapshot(page)
                    choose(page, original_bytes, confirm=False)
                    assert snapshot(page) == before
                    assert stored(page) == stable_bytes
                    cases.append("native chooser and cancelled confirmation preserve tab and storage")

                    choose(page, original_bytes, confirm=True)
                    expect(page.locator("#local-status")).to_contain_text("Imported into this tab only")
                    expect(page.locator("#price")).to_have_value("7.00")
                    expect(page.locator("#rate")).to_have_value("2.50")
                    expect(page.locator("#fixed")).to_have_value("0.30")
                    expect(page.locator("#receipt-date")).to_have_value("2025-01-15")
                    expect(page.locator("#receipt-amount")).to_have_value("12.34")
                    expect(page.locator("#receipt-verified")).not_to_be_checked()
                    expect(page.locator("[data-gate=prepare]")).to_be_checked()
                    expect(page.locator("[data-gate=offer]")).not_to_be_checked()
                    expect(page.locator("#receipt-state")).to_contain_text("Not recorded")
                    expect(page.locator("#net")).to_have_text("$6.17")
                    assert stored(page) == stable_bytes
                    assert json.loads(export(page))["receipt"] is None
                    page.locator("#save-local").click()
                    assert json.loads(stored(page))["receipt"] is None
                    page.locator("#receipt-verified").check()
                    page.locator("#save-local").click()
                    assert json.loads(stored(page)) == original
                    assert json.loads(export(page)) == original
                    page.reload()
                    expect(page.locator("#local-status")).to_contain_text("Loaded notes")
                    expect(page.locator("#receipt-verified")).to_be_checked()
                    expect(page.locator("#price")).to_have_value("7.00")
                    cases.append("real import, draft receipt, explicit save, recheck, export and reload")

                    stable_tab = snapshot(page)
                    stable_bytes = stored(page)
                    invalid = [
                        b"not-json",
                        json.dumps({**original, "schemaVersion": 2}).encode(),
                        json.dumps({**original, "gates": ["prepare", "prepare"]}).encode(),
                        json.dumps({**original, "forecast": {**original["forecast"], "processorRateBps": 10001}}).encode(),
                        json.dumps({**original, "receipt": {**original["receipt"], "accountId": "synthetic-invalid-field"}}).encode(),
                        b" " * 16385,
                    ]
                    page.evaluate("""() => {
                      const status=document.getElementById('local-status');
                      let revision=0;
                      status.dataset.fixtureRevision='0';
                      new MutationObserver(()=>status.dataset.fixtureRevision=String(++revision)).observe(
                        status,{childList:true,characterData:true,subtree:true}
                      );
                    }""")
                    for raw in invalid:
                        status = page.locator("#local-status")
                        revision = status.get_attribute("data-fixture-revision")
                        choose(page, raw)
                        expect(status).not_to_have_attribute("data-fixture-revision", revision)
                        expect(page.locator("#local-status")).to_contain_text("Import refused")
                        assert snapshot(page) == stable_tab
                        assert stored(page) == stable_bytes
                    cases.append("malformed, contradictory and oversized files preserve notes")

                    # Use actual selected File objects; delay the first read by
                    # fault injection only, without changing application bytes.
                    page.evaluate("""() => {
                      const original = File.prototype.text;
                      File.prototype.text = function(){
                        if(this.name!=='slow.json') return original.call(this);
                        return new Promise((resolve,reject)=>{
                          original.call(this).then(raw=>{
                            window.__completeFixtureRead = ()=>resolve(raw);
                            document.getElementById('import-file').dataset.fixturePending='true';
                          },reject);
                        });
                      };
                    }""")
                    newer = {**original, "forecast": {**original["forecast"], "priceCents": 1100}, "receipt": None}
                    choose(page, original_bytes, filename="slow.json")
                    expect(page.locator("#import-file")).to_have_attribute("data-fixture-pending","true")
                    choose(page, json.dumps(newer).encode(), confirm=True)
                    expect(page.locator("#price")).to_have_value("11.00")
                    page.evaluate("""async () => {
                      const complete=window.__completeFixtureRead;delete window.__completeFixtureRead;
                      delete document.getElementById('import-file').dataset.fixturePending;
                      complete();await new Promise(requestAnimationFrame);
                    }""")
                    expect(page.locator("#price")).to_have_value("11.00")
                    assert stored(page) == stable_bytes
                    choose(page, original_bytes, filename="slow.json")
                    expect(page.locator("#import-file")).to_have_attribute("data-fixture-pending","true")
                    page.once("dialog", lambda dialog: dialog.accept())
                    with page.expect_event("dialog"):
                        page.locator("#clear-local").click()
                    expect(page.locator("#local-status")).to_contain_text("Local notes cleared")
                    page.evaluate("""async () => {
                      const complete=window.__completeFixtureRead;delete window.__completeFixtureRead;
                      delete document.getElementById('import-file').dataset.fixturePending;
                      complete();await new Promise(requestAnimationFrame);
                    }""")
                    expect(page.locator("#price")).to_have_value("")
                    assert stored(page) is None
                    cases.append("new import and clear invalidate synthetically delayed real File reads")
                finally:
                    ctx.close()

                ctx, page = open_desk(denied=True)
                try:
                    expect(page.locator("#local-status")).to_contain_text("Local storage unavailable")
                    choose(page, original_bytes, confirm=True)
                    expect(page.locator("#price")).to_have_value("7.00")
                    expect(page.locator("#receipt-verified")).not_to_be_checked()
                    assert json.loads(export(page))["receipt"] is None
                    page.locator("#save-local").click()
                    expect(page.locator("#local-status")).to_contain_text("Browser saving is unavailable")
                    assert page.evaluate("Object.entries(localStorage)") == []
                    cases.append("synthetic storage denial still permits in-tab import/export")
                finally:
                    ctx.close()

                ctx, page = open_desk(date_fixture=True)
                try:
                    date = page.locator("#receipt-date")
                    amount = page.locator("#receipt-amount")
                    verified = page.locator("#receipt-verified")
                    expect(date).to_have_attribute("max", "2025-12-31")
                    date.fill("2025-12-31")
                    amount.fill("12.34")
                    verified.check()
                    expect(page.locator("#receipt-state")).to_contain_text("received on 2025-12-31")

                    page.evaluate("window.__setFixtureDate(2026,1,1)")
                    date.focus()
                    expect(date).to_have_attribute("max", "2026-01-01")
                    expect(verified).to_be_checked()
                    date.fill("2026-01-01")
                    assert not date.evaluate("el => el.validity.rangeOverflow")
                    expect(verified).not_to_be_checked()
                    verified.check()
                    assert json.loads(export(page))["receipt"]["date"] == "2026-01-01"

                    date.fill("2026-01-02")
                    assert date.evaluate("el => el.validity.rangeOverflow")
                    verified.check()
                    expect(page.locator("#receipt-state")).to_contain_text("Not recorded")
                    assert json.loads(export(page))["receipt"] is None

                    date.fill("2026-01-01")
                    verified.check()
                    page.evaluate("""() => {
                      window.__setFixtureDate(2025,12,31);
                      document.dispatchEvent(new Event('visibilitychange'));
                    }""")
                    expect(date).to_have_attribute("max", "2025-12-31")
                    assert date.evaluate("el => el.validity.rangeOverflow")
                    expect(page.locator("#receipt-state")).to_contain_text("Not recorded")
                    assert json.loads(export(page))["receipt"] is None
                    assert stored(page) is None
                    cases.append("local-midnight range refresh and clock correction preserve payout recheck and storage")
                finally:
                    ctx.close()

                assert not errors, errors
                print(json.dumps({
                    "browser": browser.version,
                    "source_sha256": {path: hashlib.sha256(data).hexdigest() for path, data in files.items()},
                    "case_count": len(cases), "cases": cases,
                    "fixture": "real mounted Chromium, isolated loopback, synthetic notes only",
                }))
                browser.close()
        finally:
            server.shutdown()
            worker.join()


if __name__ == "__main__":
    main()
