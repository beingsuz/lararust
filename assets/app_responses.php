<?php
[$script, $app, $uris] = $argv;
define('LARAVEL_START', microtime(true));
require $app . '/vendor/autoload.php';
$out = [];
foreach (json_decode($uris, true) as $uri) {
    $application = require $app . '/bootstrap/app.php';
    $kernel = $application->make(Illuminate\Contracts\Http\Kernel::class);
    $request = Illuminate\Http\Request::create($uri, 'GET');
    try {
        $response = $kernel->handle($request);
        $out[$uri] = ['status' => $response->getStatusCode(), 'type' => $response->headers->get('Content-Type'), 'body' => $response->getContent()];
        $kernel->terminate($request, $response);
    } catch (Throwable $e) {
        $out[$uri] = ['status' => 'exception', 'body' => get_class($e) . ': ' . $e->getMessage()];
    }
}
echo "\n__LARARUST__" . json_encode($out);
