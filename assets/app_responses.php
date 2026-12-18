<?php
[$script, $app, $uris] = $argv;
define('LARAVEL_START', microtime(true));
require $app . '/vendor/autoload.php';
$out = [];
foreach (json_decode($uris, true) as $uri) {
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
    $request = Illuminate\Http\Request::create($path, $method, $params, [], [], $server, $body === '' ? null : $body);
    try {
        $response = $kernel->handle($request);
        $out[$uri] = ['status' => $response->getStatusCode(), 'type' => $response->headers->get('Content-Type'), 'body' => $response->getContent()];
        $kernel->terminate($request, $response);
    } catch (Throwable $e) {
        $out[$uri] = ['status' => 'exception', 'body' => get_class($e) . ': ' . $e->getMessage()];
    }
}
echo "\n__LARARUST__" . json_encode($out);
