<?php
ini_set('memory_limit', '-1');
[$script, $app, $uris] = $argv;
define('LARAVEL_START', microtime(true));
require $app . '/vendor/autoload.php';
$out = [];
$cookies = [];
$session = null;
$user = getenv('LARARUST_GATE_USER');
if ($user !== false && $user !== '') {
    $application = require $app . '/bootstrap/app.php';
    $application->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
    $id = Illuminate\Support\Str::random(40);
    $guard = 'login_web_' . sha1(Illuminate\Auth\SessionGuard::class);
    $state = ['_token' => Illuminate\Support\Str::random(40), $guard => (int) $user, '_flash' => ['old' => [], 'new' => []]];
    if (class_exists(App\Models\UserSession::class)) {
        $tracked = App\Models\UserSession::create(['user_id' => (int) $user, 'ip_address' => '127.0.0.1', 'user_agent' => 'lararust-gate', 'last_activity' => now(), 'expires_at' => now()->addDay()]);
        $state['user_session'] = $tracked->ulid;
    }
    $payload = serialize($state);
    if ($application['config']['session.encrypt']) {
        $payload = $application['encrypter']->encrypt($payload);
    }
    $path = $application['config']['session.files'] . '/' . $id;
    file_put_contents($path, $payload);
    $name = $application['config']['session.cookie'];
    $cookie = $application['encrypter']->encrypt(Illuminate\Cookie\CookieValuePrefix::create($name, $application['encrypter']->getKey()) . $id, false);
    $cookies = [$name => $cookie];
    $session = ['path' => $path, 'payload' => $payload, 'cookie' => $name . '=' . urlencode($cookie)];
}
foreach (json_decode($uris, true) as $uri) {
    if ($session) {
        file_put_contents($session['path'], $session['payload']);
    }
    if (class_exists(Illuminate\Support\Once::class)) {
        Illuminate\Support\Once::flush();
    }
    $application = require $app . '/bootstrap/app.php';
    $kernel = $application->make(Illuminate\Contracts\Http\Kernel::class);
    $parts = explode(' ', $uri, 3);
    [$method, $path, $body] = preg_match('/^[A-Z]+$/', $parts[0]) ? [$parts[0], $parts[1] ?? '/', $parts[2] ?? ''] : ['GET', $uri, ''];
    $json = str_starts_with(ltrim($body), '{') || str_starts_with(ltrim($body), '[');
    $server = $json ? ['CONTENT_TYPE' => 'application/json', 'HTTP_ACCEPT' => 'application/json'] : ($body !== '' ? ['CONTENT_TYPE' => 'application/x-www-form-urlencoded'] : []);
    $params = [];
    if (!$json && $body !== '') {
        parse_str($body, $params);
    }
    $request = Illuminate\Http\Request::create($path, $method, $params, $cookies, [], $server, $body === '' ? null : $body);
    try {
        $response = $kernel->handle($request);
        $content = $response->getContent();
        if ($response instanceof Symfony\Component\HttpFoundation\BinaryFileResponse) {
            $content = file_get_contents($response->getFile()->getPathname());
        } elseif ($content === false) {
            ob_start();
            $response->sendContent();
            $content = ob_get_clean();
        }
        $out[$uri] = ['status' => $response->getStatusCode(), 'type' => $response->headers->get('Content-Type'), 'body' => $content];
        $kernel->terminate($request, $response);
    } catch (Throwable $e) {
        $out[$uri] = ['status' => 'exception', 'body' => get_class($e) . ': ' . $e->getMessage()];
    }
}
echo "\n__LARARUST__" . json_encode(['responses' => $out, 'session' => $session]);
