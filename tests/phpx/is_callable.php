<?php

namespace Cases;

function callable_helper()
{
    return 1;
}

class CallTarget
{
    public function hit()
    {
    }

    public static function stat()
    {
    }

    public function __invoke()
    {
    }
}

class MagicTarget
{
    public function __call($m, $a)
    {
    }
}

class IsCallableCase
{
    public function run()
    {
        $t = new CallTarget();
        return [
            is_callable([$t, 'hit']), is_callable([$t, 'nope']), is_callable([new MagicTarget(), 'any']),
            is_callable([CallTarget::class, 'stat']), is_callable('Cases\CallTarget::stat'), is_callable('Cases\CallTarget::nope'),
            is_callable($t), is_callable(new MagicTarget()), is_callable('strlen'), is_callable('Cases\callable_helper'),
            is_callable('no_such_function'), is_callable(fn () => 1), is_callable(['NoSuchClass', 'x']),
        ];
    }
}
