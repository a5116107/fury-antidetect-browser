#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""OIDC acceptance with owned PostgreSQL/Keycloak and process-local TLS trust.

No existing team database, OS certificate store or user browser is modified.
Containers use tmpfs/ephemeral data and are removed on success and failure.
"""
import argparse
import base64
import contextlib
import hashlib
import http.client
import http.server
import json
import os
from pathlib import Path
import runpy
import socket
import ssl
import subprocess
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid

HERE=Path(__file__).resolve().parent
REPO=HERE.parent
support=runpy.run_path(str(HERE/'test-mobile.py'))
helpers=runpy.run_path(str(HERE/'verify-front-proxy.py'))
KEYCLOAK='quay.io/keycloak/keycloak:26.8.2'


def command(*args,input=None):
    result=subprocess.run(args,input=input,capture_output=True,text=True,encoding='utf-8',errors='replace',timeout=120)
    if result.returncode:raise AssertionError('Owned fixture command failed: '+args[0]+': '+result.stderr[-400:])
    return result.stdout.strip()


def port():
    with socket.socket() as sock:sock.bind(('127.0.0.1',0));return sock.getsockname()[1]


def wait(check,label,seconds=60):
    deadline=time.monotonic()+seconds
    while time.monotonic()<deadline:
        try:
            value=check()
            if value:return value
        except (OSError,urllib.error.URLError):pass
        time.sleep(.2)
    raise AssertionError(label)


@contextlib.contextmanager
def database():
    assert command('docker','context','inspect','--format','{{.Endpoints.docker.Host}}').startswith('npipe:'),'Local Docker Desktop only'
    name='fury-oidc-db'
    assert not command('docker','ps','-aq','--filter','name=^/'+name+'$'),'Existing fixture retained for ownership review'
    db_port=port();cid=None
    try:
        cid=command('docker','run','--rm','-d','--name',name,'--label','fury.task=oidc',
            '--tmpfs','/var/lib/postgresql/data:rw,size=256m','-p',f'127.0.0.1:{db_port}:5432',
            '-e','POSTGRES_HOST_AUTH_METHOD=trust','-e','POSTGRES_DB=fury_fixture','postgres:16-alpine')
        wait(lambda:subprocess.run(['docker','exec',cid,'pg_isready','-h','127.0.0.1','-U','postgres'],capture_output=True).returncode==0,'Owned PostgreSQL readiness',30)
        command('docker','exec','-i',cid,'psql','-U','postgres','-v','ON_ERROR_STOP=1','-d','postgres',
            input='CREATE ROLE fury_oidc LOGIN NOSUPERUSER; ALTER DATABASE fury_fixture OWNER TO fury_oidc;')
        command('docker','exec','-i',cid,'psql','-U','postgres','-v','ON_ERROR_STOP=1','-d','fury_fixture',
            input='ALTER SCHEMA public OWNER TO fury_oidc;')
        yield cid,f'postgres://fury_oidc@127.0.0.1:{db_port}/fury_fixture'
    finally:
        if cid:command('docker','stop','--time','5',cid)
        wait(lambda:not command('docker','ps','-aq','--filter','name=^/'+name+'$'),'Owned PostgreSQL removed',20)


class CallbackIngress(http.server.BaseHTTPRequestHandler):
    def log_message(self,*_):pass
    def do_GET(self):
        if not self.path.startswith('/v1/auth/oidc/callback?'):
            self.send_error(404);return
        connection=http.client.HTTPConnection('127.0.0.1',self.server.api_port,timeout=20)
        try:
            connection.request('GET',self.path)
            response=connection.getresponse();body=response.read(1024*1024)
            self.send_response(response.status)
            for key in ('Content-Type','Cache-Control','Referrer-Policy','Content-Security-Policy'):
                if response.getheader(key):self.send_header(key,response.getheader(key))
            self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body)
        finally:connection.close()


@contextlib.contextmanager
def keycloak(root,callback_url):
    name='fury-oidc-keycloak'
    assert not command('docker','ps','-aq','--filter','name=^/'+name+'$'),'Existing Keycloak retained for ownership review'
    cert,key,_=support['certificate'](root)
    root.chmod(0o755);cert.chmod(0o644);key.chmod(0o644)
    issuer_port=port();issuer=f'https://127.0.0.1:{issuer_port}'
    user_id='34cb56d0-bb12-4c10-a3a0-4799ec6b5ffe'
    realm={'realm':'fury-acceptance','enabled':True,'sslRequired':'all','registrationAllowed':False,
        'clients':[{'clientId':'fury-desktop','publicClient':True,'standardFlowEnabled':True,'directAccessGrantsEnabled':False,
            'redirectUris':[callback_url],'attributes':{'pkce.code.challenge.method':'S256'},'webOrigins':[],'fullScopeAllowed':False}],
        'users':[{'id':user_id,'username':'fixture-member','enabled':True,'emailVerified':True,'email':'a@example.com',
            'firstName':'Fixture','lastName':'Member','credentials':[{'type':'password','value':'Fury-Only-Fixture-82!','temporary':False}]}]}
    (root/'realm.json').write_text(json.dumps(realm),encoding='utf-8');(root/'realm.json').chmod(0o644)
    cid=None
    try:
        cid=command('docker','run','--rm','-d','--name',name,'--label','fury.task=oidc',
            '--tmpfs','/opt/keycloak/data:rw,size=256m,uid=1000,gid=0',
            '-p',f'127.0.0.1:{issuer_port}:8443','-e','KC_BOOTSTRAP_ADMIN_USERNAME=fury-fixture-admin',
            '-e','KC_BOOTSTRAP_ADMIN_PASSWORD=Fury-Fixture-Admin-Only-49!',
            '-v',f'{root.resolve()}:/tmp/fury-fixture:ro',
            '-v',f'{(root/"realm.json").resolve()}:/opt/keycloak/data/import/realm.json:ro',KEYCLOAK,
            'start-dev','--import-realm','--http-enabled=false','--https-certificate-file=/tmp/fury-fixture/cert.pem',
            '--https-certificate-key-file=/tmp/fury-fixture/key.pem','--hostname='+issuer)
        tls=ssl.create_default_context(cafile=str(cert));opener=urllib.request.build_opener(urllib.request.ProxyHandler({}),urllib.request.HTTPSHandler(context=tls))
        discovery=issuer+'/realms/fury-acceptance/.well-known/openid-configuration'
        def ready():
            with opener.open(discovery,timeout=3) as reply:return json.load(reply)
        wait(ready,'Actual Keycloak HTTPS/discovery readiness',120)
        print('OIDC_KEYCLOAK: PASS (pinned26.8.2 HTTPS/discovery; exact callback; PKCE public client; fixture-only data)',flush=True)
        yield issuer+'/realms/fury-acceptance',user_id,cert,key
    finally:
        if cid:
            logs=subprocess.run(['docker','logs',cid],capture_output=True).stdout
            # No browser request/query logging is enabled in this fixture.
            (REPO/'dist-win/oidc-keycloak-runtime.log').write_bytes(logs)
            command('docker','stop','--time','5',cid)
            wait(lambda:not command('docker','ps','-aq','--filter','name=^/'+name+'$'),'Owned Keycloak removed',20)


def live(args):
    with helpers['fixture_home']('fury-oidc-') as directory,contextlib.ExitStack() as stack:
        root=Path(directory);cid,url=stack.enter_context(database());api_port=port();callback_port=port()
        base=f'http://127.0.0.1:{api_port}';callback=f'https://127.0.0.1:{callback_port}/v1/auth/oidc/callback'
        issuer,subject,cert,key=stack.enter_context(keycloak(root,callback))
        ingress=http.server.ThreadingHTTPServer(('127.0.0.1',callback_port),CallbackIngress);ingress.api_port=api_port
        tls=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);tls.load_cert_chain(cert,key);ingress.socket=tls.wrap_socket(ingress.socket,server_side=True)
        stack.enter_context(support['serving'](ingress))
        environment={**os.environ,'DATABASE_URL':url,'BIND':f'127.0.0.1:{api_port}','FURY_OPEN_SIGNUP':'1','FURY_SMTP_URL':'',
            'FURY_BUNDLE_DIR':str(root/'bundles'),'SSL_CERT_FILE':str(cert),'SSL_CERT_DIR':str(root/'no-certificate-directory')}
        log=stack.enter_context((root/'server.log').open('wb'))
        def launch(binary):
            return subprocess.Popen([str(binary.resolve())],cwd=REPO,env=environment,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
        server=launch(args.previous_server or args.server)
        def stop():
            if server.poll() is None:server.terminate();server.wait(timeout=10)
            (REPO/'dist-win/oidc-server-runtime.log').write_bytes((root/'server.log').read_bytes())
        stack.callback(stop)
        opener=urllib.request.build_opener(urllib.request.ProxyHandler({}))
        def api(method,path,body=None,token=None,expected=200):
            req=urllib.request.Request(base+path,method=method,data=None if body is None else json.dumps(body).encode(),
                headers={'Content-Type':'application/json',**({'Authorization':'Bearer '+token} if token else {})})
            try:
                with opener.open(req,timeout=25) as reply:status=reply.status;data=reply.read()
            except urllib.error.HTTPError as failure:status=failure.code;data=failure.read()
            assert status==expected,f'{method} {path.split("?")[0]}: expected{expected}, got{status}; '+data.decode(errors='replace')[:160]
            return json.loads(data) if data else None
        wait(lambda:server.poll() is None and api('GET','/v1/server'),'Actual Fury server readiness',40)
        if args.previous_server:
            old_hash=hashlib.sha256(args.previous_server.read_bytes()).hexdigest()
            assert old_hash!=hashlib.sha256(args.server.read_bytes()).hexdigest(),'Actual old/new server builds must differ'
            material=base64.b64encode(bytes(range(32))).decode()
            legacy=api('POST','/v1/auth/signup',{'email':'legacy-sqlx@example.com','password':'Legacy-Fixture-Only-91!',
                'org_name':'SQLx compatibility','public_key':material,'wrapped_private_key':material,'kdf_salt':material,'wrapped_ork':material})
            legacy_token=legacy['token'];legacy_me=api('GET','/v1/me',token=legacy_token)
            project=api('POST','/v1/projects',{'name':"Legacy'; SELECT 1; --"},legacy_token)['id']
            proxy=api('POST','/v1/proxies',{'name':'Legacy SQLx proxy','kind':'http','host':'legacy.fixture.invalid','port':8080,
                'credentials_enc':'01'*60,'wrapped_dek':'02'*60},legacy_token)['id']
            profile=api('POST',f'/v1/projects/{project}/profiles',{'name':'Legacy SQLx profile','persona_id':'win11-rtx4060-1920x1080',
                'fp_seed':'0123456789abcdef','timezone':'Etc/UTC','languages':['en'],'proxy_id':proxy},legacy_token)['id']
            expected=api('GET',f'/v1/projects/{project}/profiles',token=legacy_token)
            def table_digests():
                tables=('users','organizations','org_members','sessions','projects','profiles','proxies','_sqlx_migrations')
                query=' UNION ALL '.join("SELECT '"+table+"',md5(COALESCE(jsonb_agg(to_jsonb(t) ORDER BY to_jsonb(t)::text)::text,'[]')) FROM public.\""+table+'\" t' for table in tables)
                return command('docker','exec','-i',cid,'psql','-U','fury_oidc','-d','fury_fixture','-At','-v','ON_ERROR_STOP=1',input=query)
            for binary,phase in ((args.server,'upgrade'),(args.previous_server,'rollback'),(args.server,'re-upgrade')):
                before=table_digests();stop();server=launch(binary)
                wait(lambda:server.poll() is None and api('GET','/v1/server'),'Same-database '+phase+' readiness',40)
                assert table_digests()==before,'User/key/session/profile/migration data changes on '+phase+' startup'
                assert api('GET','/v1/me',token=legacy_token)==legacy_me,'Existing opaque session survives '+phase
                assert api('GET',f'/v1/projects/{project}/profiles',token=legacy_token)==expected,'Existing profile readback after '+phase
                api('PATCH',f'/v1/profiles/{profile}',{'name':'Compatibility '+phase,'timezone':'Etc/UTC','languages':['en'],'proxy_id':proxy},legacy_token)
                expected=api('GET',f'/v1/projects/{project}/profiles',token=legacy_token)
                assert expected[0]['name']=='Compatibility '+phase
            print('SQLX_POSTGRES_UPGRADE_ROLLBACK: PASS (actual distinct old/new server→old→new; same non-superuser database, 8table digests/migration checksums/session/key material preserved; real profile reads and writes)',flush=True)
        if args.desktop:
            assert args.agent and args.core,'Native acceptance needs actual Agent/core paths'
            launcher=runpy.run_path(str(HERE/'verify-profile-metadata-team.py'))
            origin=stack.enter_context(helpers['serve'](helpers['Server'](('127.0.0.1',0),helpers['origin']('203.0.113.61'))))
            front=stack.enter_context(helpers['serve'](helpers['proxy']('front-user','front-pass',{'check.invalid:80':origin.server_address})))
            first,_=stack.enter_context(launcher['native_client'](args,root/'owner',front,helpers,{'SSL_CERT_FILE':str(cert),'SSL_CERT_DIR':str(root/'no-certificate-directory')}))
            second,_=stack.enter_context(launcher['native_client'](args,root/'sso',front,helpers,{'SSL_CERT_FILE':str(cert),'SSL_CERT_DIR':str(root/'no-certificate-directory')}))
            kit=root/'embedded-server-kit'
            result=subprocess.run(['node',str(HERE/'verify-oidc-native.mjs'),first,second,base,issuer,callback,subject,str(kit)],cwd=REPO,timeout=300)
            assert result.returncode==0,'Actual native enterprise login/configuration/unlock/permissions'
            for relative in ('deploy/workspace.toml','server/Cargo.toml','server/src/api.rs','server/src/oidc.rs','server/src/security.rs',
                'server/src/rls_tests.rs','server/migrations/0023_oidc.sql','shared-rs/Cargo.toml'):
                assert (kit/relative).read_bytes()==(REPO/relative).read_bytes(),'Embedded server kit source drift: '+relative
            print('EMBEDDED_SERVER_KIT: PASS (actual installed Rust command exports exact maintained manifest, SQLx/API/auth/migration sources; no external deployment)',flush=True)
        password='Local-Unlock-Fixture-93!'
        # The server stores ciphertext as supplied. Native client/key roundtrip
        # is verified separately using its real key generation entry point.
        encoded=lambda data:base64.b64encode(data).decode()
        owner=api('POST','/v1/auth/signup',{'email':'owner@example.com','password':password,'org_name':'OIDC fixture',
            'public_key':encoded(os.urandom(32)),'wrapped_private_key':encoded(os.urandom(72)),'kdf_salt':encoded(os.urandom(16)),'wrapped_ork':encoded(os.urandom(80))})
        token=owner['token'];me=api('GET','/v1/me',token=token)
        provider={'org_id':me['org_id'],'slug':'fury-fixture','label':'Fixture company','issuer':issuer,'client_id':'fury-desktop',
            'redirect_uri':callback,'enabled':True,'revision':str(uuid.UUID(int=0))}
        provider=api('PUT','/v1/org/oidc',provider,token)['provider']
        bound=api('POST','/v1/org/oidc/bindings',{'user_id':me['user_id'],'subject':subject},token)
        proof='a'*64
        transaction=api('POST','/v1/auth/oidc/start',{'workspace':provider['slug'],'proof_challenge':hashlib.sha256(proof.encode()).hexdigest(),'machine_name':'Fixture browser','machine_id':'fixture-device'})
        # Only the normal provider login form is driven in a disposable browser.
        result=subprocess.run(['node',str(HERE/'verify-oidc.mjs'),transaction['authorize_url'],str(REPO/'dist-win/oidc'),
            'fixture-member','Fury-Only-Fixture-82!'],cwd=REPO,capture_output=True,text=True,encoding='utf-8',timeout=100)
        print(result.stdout,end='',flush=True)
        if result.returncode:print(result.stderr[-1800:],flush=True)
        assert result.returncode==0,'Actual Keycloak browser sign-in'
        body={'id':transaction['id'],'proof':proof}
        progress=api('POST','/v1/auth/oidc/status',body)
        assert progress['state']=='ready',progress
        session=api('POST','/v1/auth/oidc/finish',body)
        sso=session['token'];assert session['org_id']==me['org_id'] and session['role']=='owner'
        assert api('GET','/v1/me',token=sso)['user_id']==me['user_id']
        api('POST','/v1/auth/oidc/finish',body,expected=401)
        # Rotate the real Keycloak signing provider, then perform a second
        # browser authorization against newly published JWKS, not a stub.
        provider_root=issuer.rsplit('/realms/',1)[0]
        trusted=urllib.request.build_opener(urllib.request.ProxyHandler({}),urllib.request.HTTPSHandler(context=ssl.create_default_context(cafile=str(cert))))
        admin_body=urllib.parse.urlencode({'grant_type':'password','client_id':'admin-cli','username':'fury-fixture-admin','password':'Fury-Fixture-Admin-Only-49!'}).encode()
        with trusted.open(urllib.request.Request(provider_root+'/realms/master/protocol/openid-connect/token',data=admin_body),timeout=20) as reply:admin=json.load(reply)['access_token']
        def admin_call(method,path,value=None):
            request=urllib.request.Request(provider_root+path,data=None if value is None else json.dumps(value).encode(),method=method,
                headers={'Authorization':'Bearer '+admin,'Content-Type':'application/json'})
            with trusted.open(request,timeout=20) as reply:return json.loads(reply.read() or b'null')
        before=admin_call('GET','/admin/realms/fury-acceptance/keys')['active']['RS256']
        realm=admin_call('GET','/admin/realms/fury-acceptance')
        admin_call('POST','/admin/realms/fury-acceptance/components',{'name':'fury-rotation-fixture','providerId':'rsa-generated',
            'providerType':'org.keycloak.keys.KeyProvider','parentId':realm['id'],
            'config':{'priority':['200'],'enabled':['true'],'active':['true'],'algorithm':['RS256'],'keySize':['2048']}})
        wait(lambda:admin_call('GET','/admin/realms/fury-acceptance/keys')['active']['RS256']!=before,'Real Keycloak rotates active signing key',20)
        transaction=api('POST','/v1/auth/oidc/start',{'workspace':provider['slug'],'proof_challenge':hashlib.sha256(proof.encode()).hexdigest()})
        rotated=subprocess.run(['node',str(HERE/'verify-oidc.mjs'),transaction['authorize_url'],str(REPO/'dist-win/oidc'),
            'fixture-member','Fury-Only-Fixture-82!'],cwd=REPO,capture_output=True,text=True,encoding='utf-8',timeout=100)
        assert rotated.returncode==0,'Actual Keycloak authorization after key rotation'
        body={'id':transaction['id'],'proof':proof};assert api('POST','/v1/auth/oidc/status',body)['state']=='ready'
        rotated_token=api('POST','/v1/auth/oidc/finish',body)['token']
        assert api('GET','/v1/me',token=rotated_token)['user_id']==me['user_id']
        print('OIDC_KEYCLOAK_ROTATION: PASS (real IdP active RS256 key changes, new browser code and refreshed JWKS verify, opaque session works)',flush=True)
        api('DELETE','/v1/org/oidc/bindings/'+bound['id'],token=token)
        api('GET','/v1/me',token=sso,expected=401)
        api('GET','/v1/me',token=rotated_token,expected=401)
        assert api('GET','/v1/me',token=token)['user_id']==me['user_id']
        print('OIDC_REAL_LOGIN: PASS (real Keycloak HTTPS/browser→callback→single-use finish→opaque Fury session; unbind immediately401; password session retained)',flush=True)
        malicious_claims(api,cert,key,callback,provider,token,me['user_id'])
    assert not root.exists();print('OIDC_LIVE_SCRATCH: PASS (server/TLS/browser/PostgreSQL/Keycloak and writable data reclaimed)',flush=True)


def malicious_claims(api,cert,key,callback,provider,owner,user_id):
    """Exercise the real verifier against a local IdP with known RSA signatures.

    Distinct from the real Keycloak journey: claims are deliberately invalid.
    """
    import base64
    from cryptography.hazmat.primitives import hashes
    from cryptography.hazmat.primitives.asymmetric import padding,rsa
    b64=lambda value:base64.urlsafe_b64encode(value).decode().rstrip('=')
    integer=lambda value:b64(value.to_bytes((value.bit_length()+7)//8,'big'))
    keys=[rsa.generate_private_key(public_exponent=65537,key_size=2048) for _ in range(2)]
    class IdP(http.server.BaseHTTPRequestHandler):
        def log_message(self,*_):pass
        def reply(self,value):
            body=json.dumps(value).encode();self.send_response(200);self.send_header('Content-Type','application/json')
            self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body)
        def do_GET(self):
            if self.path=='/.well-known/openid-configuration':
                return self.reply({'issuer':self.server.issuer,'authorization_endpoint':self.server.issuer+'/authorize','token_endpoint':self.server.issuer+'/token',
                    'jwks_uri':self.server.jwks_url,'response_types_supported':['code'],'subject_types_supported':['public'],'id_token_signing_alg_values_supported':['RS256']})
            if self.path=='/jwks':
                public=keys[self.server.active].public_key().public_numbers()
                return self.reply({'keys':[{'kty':'RSA','use':'sig','alg':'RS256','kid':str(self.server.active),'n':integer(public.n),'e':integer(public.e)}]})
            self.send_error(404)
        def do_POST(self):
            body=self.rfile.read(int(self.headers.get('Content-Length','0')))
            fields=dict(urllib.parse.parse_qsl(body.decode()))
            actual=b64(hashlib.sha256(fields.get('code_verifier','').encode()).digest())
            if actual!=self.server.challenge or fields.get('redirect_uri')!=callback:
                self.send_error(400);return
            mode=self.server.mode;active=self.server.active;now=int(time.time())
            claims={'iss':self.server.issuer,'sub':'claim-fixture','aud':'fury-desktop','exp':now+120,'iat':now,'nonce':self.server.nonce}
            if mode=='issuer':claims['iss']='https://wrong.example'
            if mode=='audience':claims['aud']='different-client'
            if mode=='nonce':claims['nonce']='wrong-nonce'
            if mode=='expired':claims['exp']=now-120
            head=b64(json.dumps({'alg':'RS256','kid':str(active),'typ':'JWT'}).encode());body=b64(json.dumps(claims).encode())
            signed=(head+'.'+body).encode();signature=keys[1-active if mode=='signature' else active].sign(signed,padding.PKCS1v15(),hashes.SHA256())
            return self.reply({'access_token':'FIXTURE_ACCESS','token_type':'Bearer','expires_in':120,'id_token':signed.decode()+'.'+b64(signature)})
    with contextlib.ExitStack() as stack:
        endpoint=http.server.ThreadingHTTPServer(('127.0.0.1',0),IdP)
        tls=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);tls.load_cert_chain(cert,key);endpoint.socket=tls.wrap_socket(endpoint.socket,server_side=True)
        endpoint.issuer=f'https://127.0.0.1:{endpoint.server_port}';endpoint.jwks_url=endpoint.issuer+'/jwks';endpoint.active=0;endpoint.mode='valid'
        stack.enter_context(support['serving'](endpoint))
        config={**provider,'issuer':endpoint.issuer}
        config=api('PUT','/v1/org/oidc',config,owner)['provider']
        api('POST','/v1/org/oidc/bindings',{'user_id':user_id,'subject':'claim-fixture'},owner)
        tls_opener=urllib.request.build_opener(urllib.request.ProxyHandler({}),urllib.request.HTTPSHandler(context=ssl.create_default_context(cafile=str(cert))))
        for mode in ('valid','signature','issuer','audience','nonce','expired','rotated'):
            endpoint.mode=mode
            if mode=='rotated':endpoint.active=1
            proof=uuid.uuid4().hex*2
            transaction=api('POST','/v1/auth/oidc/start',{'workspace':config['slug'],'proof_challenge':hashlib.sha256(proof.encode()).hexdigest()})
            params=dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(transaction['authorize_url']).query));endpoint.nonce=params['nonce'];endpoint.challenge=params['code_challenge']
            response=tls_opener.open(callback+'?'+urllib.parse.urlencode({'state':params['state'],'code':'fixture-code'}),timeout=20)
            response.read();response.close()
            body={'id':transaction['id'],'proof':proof};progress=api('POST','/v1/auth/oidc/status',body)
            if mode in ('valid','rotated'):
                assert progress['state']=='ready',(mode,progress)
                assert api('POST','/v1/auth/oidc/finish',body)['user_id']==user_id
            else:
                assert progress=={'state':'failed','code':'sso.invalidIdentity'},(mode,progress)
                api('POST','/v1/auth/oidc/finish',body,expected=409)
            api('POST','/v1/auth/oidc/cancel',body,expected=401 if mode in ('valid','rotated') else 200)
        print('OIDC_CLAIMS: PASS (real HTTPS/RSA valid control; invalid signature/issuer/audience/nonce/expiry fail closed; rotated JWKS succeeds)',flush=True)
        endpoint.jwks_url='https://127.0.0.1:9/blocked-jwks'
        api('POST','/v1/auth/oidc/start',{'workspace':config['slug'],'proof_challenge':hashlib.sha256(('a'*64).encode()).hexdigest()},expected=403)
        print('OIDC_DISCOVERY_ORIGIN: PASS (discovery cannot fetch JWKS outside explicitly configured HTTPS issuer origin)',flush=True)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--db-tests',action='store_true',help='Run server regression against non-superuser ephemeral PostgreSQL')
    parser.add_argument('--server',type=Path,help='Real server executable for Keycloak/browser acceptance')
    parser.add_argument('--previous-server',type=Path,help='Verify old/new PostgreSQL migration and rollback in the same disposable database first')
    parser.add_argument('--desktop',type=Path,help='Native desktop and second client acceptance')
    parser.add_argument('--agent',type=Path)
    parser.add_argument('--core',type=Path)
    args=parser.parse_args()
    if args.previous_server and not args.server:parser.error('--previous-server requires --server')
    if args.db_tests:
        with database() as (_,url):
            result=subprocess.run(['cargo','test','-p','fury-server','--','--nocapture'],cwd=REPO,
                env={**os.environ,'DATABASE_URL':url,'DATABASE_SUPERUSER_URL':url.replace('fury_oidc@','postgres@')})
            assert result.returncode==0,'Server real-database regression'
        print('OIDC_DATABASE_SCRATCH: PASS (non-superuser database; container/tmpfs removed; caches retained)',flush=True)
        return
    if args.server:live(args);return
    parser.error('Choose --db-tests or --server')


if __name__=='__main__':main()
