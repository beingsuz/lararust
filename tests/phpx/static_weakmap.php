<?php

namespace Cases;

use WeakMap;

enum StaticLevel: int
{
    case Error = 400;
}

class StaticHookRegistry
{
    protected static $components;

    public static function boot()
    {
        static::$components = new WeakMap;
    }

    public static function add($target, $hook)
    {
        if (! isset(static::$components[$target])) static::$components[$target] = [];
        static::$components[$target][] = $hook;
        return count(static::$components[$target]);
    }

    public static function get($target)
    {
        return static::$components[$target] ?? null;
    }
}

class StaticWeakmap
{
    public function run()
    {
        StaticHookRegistry::boot();
        $a = new \stdClass;
        $b = new \stdClass;
        StaticHookRegistry::add($a, 'x');
        $n = StaticHookRegistry::add($a, 'y');
        return [
            $n,
            StaticHookRegistry::get($a),
            StaticHookRegistry::get($b),
            defined(StaticLevel::class . '::Error'),
            defined(StaticLevel::class . '::Nope'),
            \constant(StaticLevel::class . '::Error')->value,
        ];
    }
}
