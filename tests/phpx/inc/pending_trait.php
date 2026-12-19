<?php

namespace Cases\Translation;

class PendingBase
{
    public function __construct(protected $message)
    {
    }

    public function toString()
    {
        return 'base:' . $this->message;
    }
}

trait CreatesPendingElsewhere
{
    protected function pendingOther($message)
    {
        return new class($message) extends PendingBase implements \Stringable
        {
            public function __toString(): string
            {
                return $this->toString();
            }
        };
    }
}
