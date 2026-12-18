<?php

namespace Cases;

class FiberBasic
{
    public function run()
    {
        $current = \Fiber::getCurrent();
        $fiber = new \Fiber(fn ($a, $b) => $a * $b);
        $before = [$fiber->isStarted(), $fiber->isTerminated()];
        $fiber->start(6, 7);
        try {
            \Fiber::suspend(1);
            $error = null;
        } catch (\FiberError $e) {
            $error = get_class($e);
        }
        return [$current, $before, $fiber->isTerminated(), $fiber->getReturn(), $error];
    }
}
