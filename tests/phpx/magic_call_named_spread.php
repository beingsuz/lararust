<?php

namespace Cases;

class MagicSpreadTarget
{
    public function __call($method, $params)
    {
        return [$method, $params];
    }

    public static function __callStatic($method, $params)
    {
        return [$method, $params];
    }
}

class MagicCallNamedSpread
{
    public function run()
    {
        $params = ['view' => 'v', 'data' => [1]];
        $t = new MagicSpreadTarget();
        return [$t->renderingThing(...$params), MagicSpreadTarget::other(...$params), $t->plain(1, 2), $t->named(a: 1)];
    }
}
