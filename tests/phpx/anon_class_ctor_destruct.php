<?php

namespace Cases;

class PendingTranslated
{
    protected $message;
    protected $translation;

    public function __construct($message, $translator)
    {
        $this->message = $message;
    }

    public function translate()
    {
        $this->translation = strtoupper($this->message);
        return $this;
    }

    public function toString()
    {
        return $this->translation ?? $this->message;
    }
}

trait CreatesPending
{
    protected function pending($attribute, $message)
    {
        $destructor = $message === null
            ? fn ($message) => $this->messages[] = $message
            : fn ($message) => $this->messages[$attribute] = $message;

        return new class($message ?? $attribute, null, $destructor) extends PendingTranslated
        {
            protected $destructor;

            public function __construct($message, $translator, $destructor)
            {
                parent::__construct($message, $translator);
                $this->destructor = $destructor;
            }

            public function __destruct()
            {
                ($this->destructor)($this->toString());
            }
        };
    }
}

class AnonClassCtorDestruct
{
    use CreatesPending;

    public $messages = [];

    public function run()
    {
        $this->pending('name', 'must be set');
        $this->pending('email', null)->translate();
        return $this->messages;
    }
}
