<?php

namespace Cases;

class BacktraceModel
{
    protected function guessBelongsToRelation()
    {
        [, , $caller] = debug_backtrace(DEBUG_BACKTRACE_IGNORE_ARGS, 3);
        return $caller['function'];
    }

    public function belongsTo()
    {
        return $this->guessBelongsToRelation();
    }

    public function user()
    {
        return $this->belongsTo();
    }

    public function owner()
    {
        $f = function () {
            return debug_backtrace(DEBUG_BACKTRACE_PROVIDE_OBJECT, 2);
        };
        $t = $f();
        return [$t[0]['function'], $t[1]['function'], $t[1]['class'], get_class($t[1]['object']), isset($t[0]['file']), is_int($t[0]['line'])];
    }
}

function backtraceTop()
{
    $t = debug_backtrace();
    return [$t[0]['function'], isset($t[0]['class'])];
}

class DebugBacktraceFrames
{
    public function run()
    {
        $m = new BacktraceModel();
        return [$m->user(), $m->owner(), backtraceTop(), count(debug_backtrace(0, 1))];
    }
}
