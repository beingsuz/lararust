<?php

use Carbon\Carbon;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Collection;
use Illuminate\Support\Facades\Http;

[$script, $appPath, $callPath] = $argv;

require $appPath . '/vendor/autoload.php';

$GLOBALS['lararust_rng'] = 42;

function lararust_next()
{
    $GLOBALS['lararust_rng'] = ($GLOBALS['lararust_rng'] * 1103515245 + 12345) & 0x7fffffff;
    return $GLOBALS['lararust_rng'];
}

function lararust_random_int($min, $max)
{
    return $min + lararust_next() % ($max - $min + 1);
}

function lararust_random_bytes($count)
{
    $bytes = '';
    for ($i = 0; $i < $count; $i++) {
        $bytes .= chr((lararust_next() >> 16) & 0xff);
    }
    return $bytes;
}

function lararust_shuffle($array)
{
    $items = array_values($array);
    for ($i = count($items) - 1; $i > 0; $i--) {
        $j = lararust_random_int(0, $i);
        [$items[$i], $items[$j]] = [$items[$j], $items[$i]];
    }
    return $items;
}

function lararust_pick_keys($array, $requested)
{
    $keys = array_keys($array);
    $count = count($keys);
    if ($requested == 1) {
        return [$keys[lararust_random_int(0, $count - 1)]];
    }
    $indexes = array_slice(lararust_shuffle(range(0, $count - 1)), 0, $requested);
    sort($indexes);
    return array_map(fn ($index) => $keys[$index], $indexes);
}

foreach (['Support/Str.php', 'Collections/Arr.php', 'Encryption/Encrypter.php'] as $relative) {
    $source = file_get_contents($appPath . '/vendor/laravel/framework/src/Illuminate/' . $relative);
    $source = str_replace(['random_bytes(', 'random_int(', '(new Randomizer)->shuffleArray($array)', '(new Randomizer)->pickArrayKeys($array, $requested)'], ['\\lararust_random_bytes(', '\\lararust_random_int(', '\\lararust_shuffle($array)', '\\lararust_pick_keys($array, $requested)'], $source);
    eval('?>' . $source);
}
$app = require $appPath . '/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

if ($callPath === '--warmup') {
    exit(0);
}

function lararust_boot_extension($class)
{
    $extension = new $class([]);
    if (method_exists($extension, 'boot')) {
        $extension->boot();
    }
    Illuminate\Support\Facades\Route::getRoutes()->refreshNameLookups();
}

if ($callPath === '--config') {
    lararust_boot_extension($argv[3]);
    $routes = [];
    foreach (Illuminate\Support\Facades\Route::getRoutes() as $route) {
        if ($route->getName()) {
            $routes[$route->getName()] = ['uri' => $route->uri(), 'methods' => $route->methods()];
        }
    }
    $groups = [];
    $langPath = lang_path(config('app.locale'));
    foreach (glob($langPath . '/*.php') ?: [] as $file) {
        $groups[basename($file, '.php')] = require $file;
    }
    $jsonFile = lang_path(config('app.locale') . '.json');
    echo "\n__LARARUST__" . json_encode([
        'lang' => ['groups' => $groups, 'json' => file_exists($jsonFile) ? json_decode(file_get_contents($jsonFile), true) : []],
        'app' => ['url' => config('app.url'), 'key' => config('app.key'), 'cipher' => config('app.cipher'), 'name' => config('app.name')],
        'settings' => config('settings') ?? [],
        'routes' => $routes,
    ]);
    exit(0);
}

$call = json_decode(file_get_contents($callPath), true);
Carbon::setTestNow(Carbon::parse($call['now'] ?? '2026-01-01 00:00:00'));

Illuminate\Support\Str::createUlidsUsing(function () {
    $alphabet = '0123456789ABCDEFGHJKMNPQRSTVWXYZ';
    $bits = '00' . str_pad(decbin((int) Carbon::now()->getTimestampMs()), 48, '0', STR_PAD_LEFT);
    foreach (str_split(lararust_random_bytes(10)) as $byte) {
        $bits .= str_pad(decbin(ord($byte)), 8, '0', STR_PAD_LEFT);
    }
    $out = '';
    foreach (str_split($bits, 5) as $chunk) {
        $out .= $alphabet[bindec($chunk)];
    }
    return Symfony\Component\Uid\Ulid::fromString($out);
});

$sequence = Http::sequence();
foreach ($call['http'] ?? [] as $response) {
    $sequence->push($response['body'] ?? '', $response['status'] ?? 200, $response['headers'] ?? []);
}
Http::fake(['*' => $sequence]);
Http::preventStrayRequests();

function lararust_resolve($arg)
{
    if (is_array($arg) && isset($arg['__request'])) {
        $spec = $arg['__request'];
        $content = $spec['content'] ?? (isset($spec['json']) ? json_encode($spec['json']) : null);
        $request = Illuminate\Http\Request::create($spec['uri'] ?? '/', $spec['method'] ?? 'POST', $spec['params'] ?? [], [], [], [], $content);
        foreach ($spec['query'] ?? [] as $key => $value) {
            $request->query->set($key, $value);
        }
        foreach ($spec['headers'] ?? [] as $name => $value) {
            $request->headers->set($name, $value);
        }
        if (isset($spec['json']) && !isset($spec['headers']['content-type'])) {
            $request->headers->set('content-type', 'application/json');
        }
        return $request;
    }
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
    if ($value instanceof Illuminate\Http\JsonResponse) {
        return ['__json' => lararust_normalize(json_decode($value->getContent(), true)), '__status' => $value->getStatusCode()];
    }
    if ($value instanceof Illuminate\Http\RedirectResponse) {
        return ['__redirect' => $value->getTargetUrl()];
    }
    if ($value instanceof stdClass) {
        return ['__object' => lararust_normalize(get_object_vars($value))];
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

$namespace = substr($call['class'], 0, (int) strrpos($call['class'], '\\'));
if ($namespace !== '') {
    eval('namespace ' . $namespace . '; function str_shuffle($string) { return implode(\'\', \\lararust_shuffle(str_split($string))); } function uniqid($prefix = \'\', $more_entropy = false) { return $prefix . sprintf(\'%013x\', \\lararust_next()); } function mt_rand(...$args) { return $args ? \\lararust_random_int($args[0], $args[1]) : \\lararust_next(); } function rand(...$args) { return $args ? \\lararust_random_int($args[0], $args[1]) : \\lararust_next(); } function random_int($min, $max) { return \\lararust_random_int($min, $max); }');
}
lararust_boot_extension($call['class']);

if (!empty($call['auth'])) {
    Illuminate\Support\Facades\Auth::setUser(App\Models\User::find($call['auth']));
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
