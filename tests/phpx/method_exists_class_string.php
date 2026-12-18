<?php

namespace Cases;

interface MarkerMiddleware
{
}

class PlainController
{
    public function __call($m, $a)
    {
        return null;
    }

    public function authorize()
    {
    }
}

class MarkedController implements MarkerMiddleware
{
    public static function middleware()
    {
        return [];
    }
}

class MethodExistsClassString
{
    public function run()
    {
        return [
            method_exists(PlainController::class, 'getMiddleware'),
            method_exists(PlainController::class, 'authorize'),
            method_exists(new PlainController(), 'getMiddleware'),
            is_a(PlainController::class, MarkerMiddleware::class, true),
            is_a(MarkedController::class, MarkerMiddleware::class, true),
            is_a(MarkedController::class, MarkerMiddleware::class),
            method_exists('Laravel\\Passport\\Http\\Controllers\\Nope', 'x'),
        ];
    }
}
