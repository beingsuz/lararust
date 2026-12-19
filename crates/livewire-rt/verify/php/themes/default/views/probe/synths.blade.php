<div>
    <p id="total">{{ $total }} {{ $total->formatted->price }} {{ $total->has_setup_fee ? 'setup' : 'nosetup' }} {{ $total->discount }}</p>
    <p id="free">{{ $free }}</p>
    <p id="when">{{ $when->format('Y-m-d H:i') }} {{ $due->format('Y-m-d') }}</p>
    <p id="invoices">@foreach ($invoices as $invoice){{ $invoice->number }};@endforeach {{ count($none) }}</p>
    <p id="status">{{ $status->value }} {{ $maybe?->value ?? 'none' }}</p>
</div>
