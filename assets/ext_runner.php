<?php

use Carbon\Carbon;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Collection;
use Illuminate\Support\Facades\Http;

[$script, $appPath, $callPath] = $argv;

require $appPath . '/vendor/autoload.php';
$app = require $appPath . '/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

if ($callPath === '--warmup') {
    exit(0);
}

$call = json_decode(file_get_contents($callPath), true);
Carbon::setTestNow(Carbon::parse($call['now'] ?? '2026-01-01 00:00:00'));

$sequence = Http::sequence();
foreach ($call['http'] ?? [] as $response) {
    $sequence->push($response['body'] ?? '', $response['status'] ?? 200, $response['headers'] ?? []);
}
Http::fake(['*' => $sequence]);
Http::preventStrayRequests();

function lararust_resolve($arg)
{
    if (is_array($arg) && isset($arg['__model'])) {
        return $arg['__model']::find($arg['id']);
    }
    return $arg;
}

function lararust_normalize($value)
{
    if ($value instanceof Model) {
        return ['__model' => get_class($value), 'attributes' => lararust_normalize($value->attributesToArray())];
    }
    if ($value instanceof Collection) {
        return lararust_normalize($value->all());
    }
    if ($value instanceof Carbon) {
        return $value->toJSON();
    }
    if ($value instanceof Illuminate\Contracts\View\View) {
        return ['__view' => $value->name()];
    }
    if ($value instanceof Illuminate\Support\HtmlString) {
        return ['__html' => $value->toHtml()];
    }
    if ($value instanceof BackedEnum) {
        return $value->value;
    }
    if (is_array($value)) {
        return array_map('lararust_normalize', $value);
    }
    if (is_object($value)) {
        return ['__class' => get_class($value)];
    }
    if (is_float($value)) {
        return ['__float' => var_export($value, true)];
    }
    return $value;
}

$out = ['method' => $call['method']];
try {
    $extension = new $call['class']($call['config'] ?? []);
    $args = array_map('lararust_resolve', $call['args'] ?? []);
    $out['result'] = lararust_normalize($extension->{$call['method']}(...$args));
} catch (Throwable $e) {
    $out['exception'] = ['class' => get_class($e), 'message' => $e->getMessage()];
}

$out['requests'] = array_map(function ($pair) {
    $request = $pair[0];
    $headers = [];
    foreach ($request->headers() as $name => $values) {
        $lower = strtolower($name);
        if (in_array($lower, ['user-agent', 'content-length', 'host'], true)) {
            continue;
        }
        $headers[$lower] = implode(', ', $values);
    }
    ksort($headers);
    return ['method' => $request->method(), 'url' => $request->url(), 'headers' => (object) $headers, 'body' => $request->body()];
}, Http::recorded()->all());

echo "\n__LARARUST__" . json_encode($out);
